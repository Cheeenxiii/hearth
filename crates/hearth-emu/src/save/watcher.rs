//! Durability of the files a core writes itself.
//!
//! Some cores keep their saves as files in the directory the host gives
//! them (memory cards, system storage). The kernel reports each file the
//! core closes after writing or moves into place, and the watcher syncs it
//! and its directory at once, so a crash right after an in-game save loses
//! nothing. A file the core keeps open is synced at the next pause or exit
//! ([`sync_tree`]). The watcher's thread blocks on the kernel and lives as
//! long as the process.

use std::collections::HashMap;
use std::fs::{DirEntry, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use anyhow::Context as _;
use inotify::{EventMask, Inotify, WatchDescriptor, WatchMask};

const MASK: WatchMask = WatchMask::CLOSE_WRITE
    .union(WatchMask::MOVED_TO)
    .union(WatchMask::CREATE)
    .union(WatchMask::ONLYDIR);

/// Whether the files a core wrote are on the storage, shared by the threads
/// that sync them.
#[derive(Clone, Debug)]
pub struct Watch {
    failed: Arc<AtomicBool>,
    /// Sent a message when [`Watch::failed`] becomes true.
    changed: calloop::channel::Sender<()>,
}

impl Watch {
    /// Whether a file the core wrote may not have reached the storage: a
    /// sync failed, or the watcher stopped. This lasts until the game ends,
    /// since a second sync can succeed without the data.
    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }

    /// Records that a sync failed.
    pub fn fail(&self) {
        if !self.failed.swap(true, Ordering::AcqRel) {
            // The receiver is gone only when the engine is exiting.
            let _ = self.changed.send(());
        }
    }
}

/// Starts watching `dir` and every directory created under it.
/// `changed` is sent a message when [`Watch::failed`] becomes true.
pub fn watch(dir: &Path, changed: calloop::channel::Sender<()>) -> anyhow::Result<Watch> {
    let watcher = Watcher::new(dir, changed)?;
    let watch = watcher.watch.clone();
    thread::Builder::new()
        .name("save-watcher".into())
        .spawn(move || watcher.run())
        .context("cannot start the save watcher")?;
    Ok(watch)
}

struct Watcher {
    inotify: Inotify,
    dirs: HashMap<WatchDescriptor, PathBuf>,
    watch: Watch,
}

impl Watcher {
    fn new(dir: &Path, changed: calloop::channel::Sender<()>) -> anyhow::Result<Watcher> {
        let mut watcher = Watcher {
            inotify: Inotify::init().context("cannot create an inotify instance")?,
            dirs: HashMap::new(),
            watch: Watch {
                failed: Arc::new(AtomicBool::new(false)),
                changed,
            },
        };
        watcher.add_tree(dir)?;
        Ok(watcher)
    }

    fn add_tree(&mut self, dir: &Path) -> anyhow::Result<()> {
        let descriptor = self
            .inotify
            .watches()
            .add(dir, MASK)
            .with_context(|| format!("cannot watch {}", dir.display()))?;
        self.dirs.insert(descriptor, dir.to_path_buf());
        let entries =
            std::fs::read_dir(dir).with_context(|| format!("cannot list {}", dir.display()))?;
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                unless_removed(self.add_tree(&entry.path()))?;
            }
        }
        Ok(())
    }

    fn run(mut self) {
        loop {
            if let Err(error) = self.handle_events() {
                tracing::error!(%error, "no longer watching the core's save files");
                self.watch.fail();
                return;
            }
        }
    }

    /// Waits for events, then syncs what they tell of.
    fn handle_events(&mut self) -> io::Result<()> {
        let mut buffer = [0u8; 4096];
        let mut new_dirs: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut overflow = false;
        for event in self.inotify.read_events_blocking(&mut buffer)? {
            if event.mask.contains(EventMask::Q_OVERFLOW) {
                overflow = true;
                continue;
            }
            // The directory was removed, and its watch with it.
            if event.mask.contains(EventMask::IGNORED) {
                self.dirs.remove(&event.wd);
                continue;
            }
            let (Some(dir), Some(name)) = (self.dirs.get(&event.wd), event.name) else {
                continue;
            };
            let path = dir.join(name);
            if event.mask.contains(EventMask::ISDIR) {
                if event
                    .mask
                    .intersects(EventMask::CREATE | EventMask::MOVED_TO)
                {
                    new_dirs.push((path, dir.clone()));
                }
            } else if event
                .mask
                .intersects(EventMask::CLOSE_WRITE | EventMask::MOVED_TO)
                && let Err(error) = sync(&path, dir)
            {
                tracing::error!(path = %path.display(), "cannot sync a core's save: {error:#}");
                self.watch.fail();
            }
        }
        // Files written in a new directory before its watch existed, or
        // whose events the kernel dropped, are synced now.
        let resync = if overflow {
            self.dirs.values().cloned().collect()
        } else {
            Vec::new()
        };
        for (dir, parent) in new_dirs {
            let synced = unless_removed(self.add_tree(&dir))
                .and_then(|()| sync_tree(&dir))
                .and_then(|()| unless_removed(sync_dir(&parent)));
            if let Err(error) = synced {
                tracing::error!("{error:#}");
                self.watch.fail();
            }
        }
        for dir in resync {
            if let Err(error) = sync_tree(&dir) {
                tracing::error!("{error:#}");
                self.watch.fail();
            }
        }
        Ok(())
    }
}

/// `result`, but for the failure of a step that did not find its file: the
/// core removed it meanwhile, and nothing of it is to be kept.
fn unless_removed(result: anyhow::Result<()>) -> anyhow::Result<()> {
    match result {
        Err(error)
            if error
                .downcast_ref::<io::Error>()
                .is_some_and(|cause| cause.kind() == ErrorKind::NotFound) =>
        {
            Ok(())
        }
        result => result,
    }
}

/// Makes every regular file under `dir` durable, with the directories that
/// name them; `dir`'s own entry is its parent's business. Entries the core
/// removes meanwhile are skipped. A failure does not keep the rest from
/// being synced; the first one is returned.
pub fn sync_tree(dir: &Path) -> anyhow::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).with_context(|| format!("cannot list {}", dir.display())),
    };
    let mut result = Ok(());
    for entry in entries {
        let synced = entry
            .with_context(|| format!("cannot list {}", dir.display()))
            .and_then(|entry| sync_entry(&entry));
        result = result.and(synced);
    }
    result.and(unless_removed(sync_dir(dir)))
}

fn sync_entry(entry: &DirEntry) -> anyhow::Result<()> {
    match entry.file_type() {
        Ok(kind) if kind.is_dir() => sync_tree(&entry.path()),
        Ok(_) => sync_file(&entry.path()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// Makes `dir`'s entries durable.
pub fn sync_dir(dir: &Path) -> anyhow::Result<()> {
    File::open(dir)
        .and_then(|dir| dir.sync_all())
        .with_context(|| format!("cannot sync {}", dir.display()))
}

/// Makes `path` durable if it is a regular file. A file removed meanwhile
/// has nothing to keep; opening without blocking keeps a FIFO from holding
/// the caller.
fn sync_file(path: &Path) -> anyhow::Result<()> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(error).with_context(|| format!("cannot open {}", path.display()));
        }
    };
    if !file.metadata()?.is_file() {
        return Ok(());
    }
    file.sync_all()
        .with_context(|| format!("cannot sync {}", path.display()))
}

fn sync(path: &Path, dir: &Path) -> anyhow::Result<()> {
    sync_file(path)?;
    unless_removed(sync_dir(dir))
}

#[cfg(test)]
mod tests {
    use rustix::fs::{CWD, FileType, Mode, mknodat};

    use super::*;

    #[test]
    fn sync_tree_syncs_nested_files_and_passes_over_a_fifo() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let cards = dir.path().join("cards");
        std::fs::create_dir(&cards)?;
        std::fs::write(cards.join("card1.mcd"), [1; 128])?;
        mknodat(
            CWD,
            cards.join("pipe"),
            FileType::Fifo,
            Mode::RUSR | Mode::WUSR,
            0,
        )?;
        sync_tree(dir.path())
    }

    #[test]
    fn sync_tree_of_a_removed_directory_has_nothing_to_do() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        sync_tree(&dir.path().join("gone"))
    }

    #[test]
    fn a_directory_the_core_removes_is_forgotten_and_is_no_failure() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let old = dir.path().join("old");
        std::fs::create_dir(&old)?;
        let (changed, _changes) = calloop::channel::channel();
        let mut watcher = Watcher::new(dir.path(), changed)?;
        assert_eq!(watcher.dirs.len(), 2);

        // The events wait in the kernel, so the watcher finds nothing left.
        std::fs::write(old.join("card.tmp"), [1; 128])?;
        std::fs::remove_dir_all(&old)?;
        let new = dir.path().join("new");
        std::fs::create_dir(&new)?;
        std::fs::remove_dir(&new)?;
        watcher.handle_events()?;

        assert!(!watcher.watch.failed());
        assert_eq!(watcher.dirs.len(), 1);
        Ok(())
    }
}
