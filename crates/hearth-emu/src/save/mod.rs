//! Game saves: the media a game writes, kept on disk.
//!
//! The policy is [ADR 0013](../../../../docs/adr/0013-game-saves.md). Media
//! the core exposes as memory (cartridge save memory, real-time clock) are
//! compared with their last copy after every emulated frame and committed
//! to one container per game ([`container`]) when the [`CommitPolicy`] says
//! so. Files a core writes itself go to [`core_directory`] and are made
//! durable as soon as they are written ([`watcher`]). Pausing and stopping
//! commit everything at once. The emulation thread only copies memory:
//! every write and sync happens on the writer thread.

mod container;
mod policy;
mod watcher;

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;

use anyhow::Context as _;

pub use self::container::{Medium, Snapshot};
pub use self::policy::{CommitPolicy, SettleOrDeadline};

/// The memory media of a game as they are now; `None` when the game has
/// no such medium.
#[derive(Clone, Copy, Debug, Default)]
pub struct Media<'a> {
    pub save_ram: Option<&'a [u8]>,
    pub rtc: Option<&'a [u8]>,
}

impl<'a> Media<'a> {
    fn get(&self, medium: Medium) -> Option<&'a [u8]> {
        match medium {
            Medium::SaveRam => self.save_ram,
            Medium::Rtc => self.rtc,
        }
    }
}

/// The directory a core may write its own save files in.
pub fn core_directory(save_dir: &Path) -> PathBuf {
    save_dir.join("core")
}

/// What the emulation thread knows of the media.
#[derive(Debug, Default)]
struct Seen {
    /// Each medium as of the last frame.
    media: Snapshot,
    /// A change has not been committed yet.
    dirty: bool,
}

impl Seen {
    /// Records the media; returns whether they changed since the last frame.
    fn update(&mut self, media: Media<'_>) -> bool {
        let mut changed = false;
        for medium in Medium::ALL {
            changed |= self.media.update(medium, media.get(medium));
        }
        self.dirty |= changed;
        changed
    }
}

enum Job {
    Commit(Snapshot),
    /// Makes every commit so far, and every file the core wrote, durable.
    Flush(mpsc::Sender<anyhow::Result<()>>),
}

/// The save directory, ready before the core loads: the core's directory
/// exists, durably, and is watched, and the last commit is read.
pub struct SaveDirectory {
    writer: Writer,
    loaded: Snapshot,
}

impl SaveDirectory {
    pub fn open(save_dir: &Path) -> anyhow::Result<SaveDirectory> {
        let core_dir = core_directory(save_dir);
        std::fs::create_dir_all(&core_dir)
            .with_context(|| format!("cannot create {}", core_dir.display()))?;
        watcher::sync_dir(save_dir)?;
        let store = container::Store::open(save_dir)?;
        let loaded = store.current().cloned().unwrap_or_default();
        let watch = watcher::watch(&core_dir)?;
        let (jobs, receiver) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("save-writer".into())
            .spawn(move || write(store, &core_dir, &watch, &receiver))
            .context("cannot start the save writer")?;
        Ok(SaveDirectory {
            writer: Writer {
                jobs: Some(jobs),
                thread: Some(thread),
            },
            loaded,
        })
    }

    /// The media of the last commit, for the core.
    pub fn loaded(&self) -> &Snapshot {
        &self.loaded
    }

    /// Starts following the media, as the core left them after loading the
    /// game and its save; nothing is committed for them.
    pub fn start(self, media: Media<'_>, policy: Box<dyn CommitPolicy>) -> Saves {
        let mut seen = Seen::default();
        seen.update(media);
        seen.dirty = false;
        Saves {
            seen,
            policy,
            writer: self.writer,
        }
    }
}

/// The game's saves, followed frame by frame.
pub struct Saves {
    seen: Seen,
    policy: Box<dyn CommitPolicy>,
    writer: Writer,
}

impl Saves {
    /// Called after every emulated frame.
    pub fn frame(&mut self, media: Media<'_>) {
        let changed = self.seen.update(media);
        if self.policy.frame(changed, self.seen.dirty) {
            self.commit();
        }
    }

    pub fn set_frame_rate(&mut self, fps: f64) {
        self.policy.set_frame_rate(fps);
    }

    /// Commits the media as they are, whatever the policy says, and
    /// returns once everything the game saved is on the storage.
    pub fn flush(&mut self, media: Media<'_>) -> anyhow::Result<()> {
        self.seen.update(media);
        if self.seen.dirty {
            self.commit();
        }
        self.sync()
    }

    /// Returns once every commit so far, and every file the core wrote, is
    /// on the storage. For the files a core writes as it unloads.
    pub fn sync(&mut self) -> anyhow::Result<()> {
        let (done, result) = mpsc::channel();
        self.writer.send(Job::Flush(done));
        result.recv().context("the save writer stopped")?
    }

    fn commit(&mut self) {
        self.seen.dirty = false;
        self.policy.committed();
        self.writer.send(Job::Commit(self.seen.media.clone()));
    }
}

/// The writer thread, which ends when its jobs are dropped.
struct Writer {
    jobs: Option<mpsc::Sender<Job>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Writer {
    fn send(&self, job: Job) {
        // The thread ends only when `jobs` is dropped, and a panic on it
        // aborts the process, so a send cannot fail while `self` lives.
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn write(
    mut store: container::Store,
    core_dir: &Path,
    watch: &watcher::Watch,
    jobs: &mpsc::Receiver<Job>,
) {
    // A failed commit is kept and retried with the next job, so the newest
    // media always win and a flush reports the failure.
    let mut failed: Option<(Snapshot, anyhow::Error)> = None;
    while let Ok(job) = jobs.recv() {
        match job {
            Job::Commit(snapshot) => {
                failed = store.commit(&snapshot).err().map(|error| {
                    tracing::error!("cannot commit the game's save: {error:#}");
                    (snapshot, error)
                });
            }
            Job::Flush(done) => {
                if let Some((snapshot, _)) = failed.take() {
                    failed = store.commit(&snapshot).err().map(|error| (snapshot, error));
                }
                let result = match &failed {
                    Some((_, error)) => Err(anyhow::anyhow!("{error:#}")),
                    None if watch.failed() => Err(anyhow::anyhow!(
                        "a file the core wrote may not have reached the storage"
                    )),
                    None => watcher::sync_tree(core_dir),
                };
                let _ = done.send(result);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media(save_ram: &[u8]) -> Media<'_> {
        Media {
            save_ram: Some(save_ram),
            rtc: None,
        }
    }

    fn start(directory: SaveDirectory, save_ram: &[u8]) -> Saves {
        directory.start(media(save_ram), Box::new(SettleOrDeadline::new(60.0)))
    }

    #[test]
    fn a_flushed_save_is_loaded_back() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let directory = SaveDirectory::open(dir.path())?;
        assert_eq!(directory.loaded(), &Snapshot::default());
        let mut saves = start(directory, &[0; 16]);
        saves.flush(media(&[5; 16]))?;
        drop(saves);
        let directory = SaveDirectory::open(dir.path())?;
        assert_eq!(directory.loaded().get(Medium::SaveRam), Some(&[5; 16][..]));
        Ok(())
    }

    #[test]
    fn nothing_is_written_before_the_game_writes() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut saves = start(SaveDirectory::open(dir.path())?, &[0; 16]);
        for _ in 0..1000 {
            saves.frame(media(&[0; 16]));
        }
        saves.flush(media(&[0; 16]))?;
        let entries: Vec<_> = std::fs::read_dir(dir.path())?.collect::<Result<_, _>>()?;
        assert_eq!(entries.len(), 1, "only the core directory: {entries:?}");
        Ok(())
    }

    #[test]
    fn a_save_during_play_is_committed_without_a_flush() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut saves = start(SaveDirectory::open(dir.path())?, &[0; 16]);
        for _ in 0..=30 {
            saves.frame(media(&[9; 16]));
        }
        // Dropping joins the writer, which has the commit queued.
        drop(saves);
        let directory = SaveDirectory::open(dir.path())?;
        assert_eq!(directory.loaded().get(Medium::SaveRam), Some(&[9; 16][..]));
        Ok(())
    }
}
