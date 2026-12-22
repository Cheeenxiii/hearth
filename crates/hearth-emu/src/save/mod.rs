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

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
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

/// Why the game's save is not on the storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveError {
    /// The storage is full or the quota is used up.
    NoSpace,
    /// Any other cause.
    Failed,
}

impl SaveError {
    /// Classifies a failure by the I/O errors in its chain.
    fn of(error: &anyhow::Error) -> SaveError {
        let no_space = error
            .chain()
            .filter_map(|cause| cause.downcast_ref::<io::Error>())
            .any(|cause| matches!(cause.raw_os_error(), Some(libc::ENOSPC | libc::EDQUOT)));
        if no_space {
            SaveError::NoSpace
        } else {
            SaveError::Failed
        }
    }
}

/// Whether the saves are on the storage, as the writer thread and the
/// watcher last found out.
#[derive(Clone, Debug)]
struct Health {
    /// Why the last commit failed, if it did.
    commit: Arc<Mutex<Option<SaveError>>>,
    watch: watcher::Watch,
    /// Told on every change, so that the main loop can announce it.
    changed: calloop::channel::Sender<()>,
}

impl Health {
    fn get(&self) -> Option<SaveError> {
        self.lock()
            .or(self.watch.failed().then_some(SaveError::Failed))
    }

    fn set(&self, new: Option<SaveError>) {
        let old = std::mem::replace(&mut *self.lock(), new);
        if old != new {
            // The receiver is gone only when the engine is exiting.
            let _ = self.changed.send(());
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<SaveError>> {
        // Nothing panics while holding the lock (a panic aborts the
        // process), so poisoning cannot be observed.
        self.commit
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The directory a core may write its own save files in.
pub fn core_directory(save_dir: &Path) -> PathBuf {
    save_dir.join("core")
}

/// What the emulation thread knows of the media.
#[derive(Debug, Default)]
struct Seen {
    /// Each medium as the core last exposed it, else as it was loaded.
    media: Snapshot,
    /// Media of the save that the core did not expose at some frame, each
    /// logged once.
    withheld: Vec<Medium>,
    /// A change has not been committed yet.
    dirty: bool,
}

impl Seen {
    /// Records the media; returns whether they changed since the last frame.
    /// A medium of the save that the core does not expose keeps its content.
    fn update(&mut self, media: Media<'_>) -> bool {
        let mut changed = false;
        for medium in Medium::ALL {
            if let Some(data) = media.get(medium) {
                changed |= self.media.update(medium, data);
            } else if self.media.get(medium).is_some() && !self.withheld.contains(&medium) {
                tracing::warn!(?medium, "the core does not expose a medium of the save");
                self.withheld.push(medium);
            }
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
    health: Health,
    loaded: Snapshot,
}

impl SaveDirectory {
    /// `changed` is sent a message whenever [`Saves::error`] changes.
    pub fn open(
        save_dir: &Path,
        changed: calloop::channel::Sender<()>,
    ) -> anyhow::Result<SaveDirectory> {
        let core_dir = core_directory(save_dir);
        std::fs::create_dir_all(&core_dir)
            .with_context(|| format!("cannot create {}", core_dir.display()))?;
        watcher::sync_dir(save_dir)?;
        let store = container::Store::open(save_dir)?;
        let loaded = store.current().cloned().unwrap_or_default();
        let watch = watcher::watch(&core_dir, changed.clone())?;
        let (jobs, receiver) = mpsc::channel();
        let health = Health {
            commit: Arc::new(Mutex::new(None)),
            watch,
            changed,
        };
        let thread = thread::Builder::new()
            .name("save-writer".into())
            .spawn({
                let health = health.clone();
                move || write(store, &core_dir, &health, &receiver)
            })
            .context("cannot start the save writer")?;
        Ok(SaveDirectory {
            writer: Writer {
                jobs: Some(jobs),
                thread: Some(thread),
            },
            health,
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
        let mut seen = Seen {
            media: self.loaded,
            ..Seen::default()
        };
        seen.update(media);
        seen.dirty = false;
        Saves {
            seen,
            policy,
            writer: self.writer,
            health: self.health,
        }
    }
}

/// The game's saves, followed frame by frame.
pub struct Saves {
    seen: Seen,
    policy: Box<dyn CommitPolicy>,
    writer: Writer,
    health: Health,
}

impl Saves {
    /// Why the last attempt to write the saves failed; `None` when every
    /// save so far is on the storage. A failed commit is retried with the
    /// next commit or flush.
    pub fn error(&self) -> Option<SaveError> {
        self.health.get()
    }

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
    /// on the storage, trying a failed commit again. For the files a core
    /// writes as it unloads.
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
    health: &Health,
    jobs: &mpsc::Receiver<Job>,
) {
    // A failed commit is kept and retried with the next job, so the newest
    // media always win and a flush reports the failure.
    let mut failed: Option<(Snapshot, anyhow::Error)> = None;
    while let Ok(job) = jobs.recv() {
        let reply = match job {
            Job::Commit(snapshot) => {
                failed = store.commit(&snapshot).err().map(|error| {
                    tracing::error!("cannot commit the game's save: {error:#}");
                    (snapshot, error)
                });
                None
            }
            Job::Flush(done) => {
                if let Some((snapshot, _)) = failed.take() {
                    failed = store.commit(&snapshot).err().map(|error| (snapshot, error));
                }
                // Also when the commit failed: one medium must not cost
                // another its place on the storage.
                if let Err(error) = watcher::sync_tree(core_dir) {
                    tracing::error!("cannot sync the files the core wrote: {error:#}");
                    health.watch.fail();
                }
                let result = match &failed {
                    Some((_, error)) => Err(anyhow::anyhow!("{error:#}")),
                    None if health.watch.failed() => Err(anyhow::anyhow!(
                        "a file the core wrote may not have reached the storage"
                    )),
                    None => Ok(()),
                };
                Some((done, result))
            }
        };
        health.set(failed.as_ref().map(|(_, error)| SaveError::of(error)));
        if let Some((done, result)) = reply {
            let _ = done.send(result);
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

    fn open(save_dir: &Path) -> anyhow::Result<SaveDirectory> {
        let (changed, _) = calloop::channel::channel();
        SaveDirectory::open(save_dir, changed)
    }

    fn start(directory: SaveDirectory, save_ram: &[u8]) -> Saves {
        directory.start(media(save_ram), Box::new(SettleOrDeadline::new(60.0)))
    }

    #[test]
    fn a_flushed_save_is_loaded_back() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let directory = open(dir.path())?;
        assert_eq!(directory.loaded(), &Snapshot::default());
        let mut saves = start(directory, &[0; 16]);
        saves.flush(media(&[5; 16]))?;
        drop(saves);
        let directory = open(dir.path())?;
        assert_eq!(directory.loaded().get(Medium::SaveRam), Some(&[5; 16][..]));
        Ok(())
    }

    #[test]
    fn nothing_is_written_before_the_game_writes() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut saves = start(open(dir.path())?, &[0; 16]);
        for _ in 0..1000 {
            saves.frame(media(&[0; 16]));
        }
        saves.flush(media(&[0; 16]))?;
        let entries: Vec<_> = std::fs::read_dir(dir.path())?.collect::<Result<_, _>>()?;
        assert_eq!(entries.len(), 1, "only the core directory: {entries:?}");
        Ok(())
    }

    #[test]
    fn a_medium_the_core_does_not_expose_stays_in_the_save() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let clock = |rtc| Media {
            save_ram: None,
            rtc: Some(rtc),
        };
        let mut saves = start(open(dir.path())?, &[0; 16]);
        saves.flush(media(&[5; 16]))?;
        // Withheld during play, for longer than both generations last.
        saves.flush(clock(&[1; 8]))?;
        saves.flush(clock(&[2; 8]))?;
        drop(saves);
        // Withheld from the launch on.
        let mut saves =
            open(dir.path())?.start(clock(&[2; 8]), Box::new(SettleOrDeadline::new(60.0)));
        saves.flush(clock(&[3; 8]))?;
        saves.flush(clock(&[4; 8]))?;
        drop(saves);
        let directory = open(dir.path())?;
        assert_eq!(directory.loaded().get(Medium::SaveRam), Some(&[5; 16][..]));
        assert_eq!(directory.loaded().get(Medium::Rtc), Some(&[4; 8][..]));
        Ok(())
    }

    #[test]
    fn a_save_during_play_is_committed_without_a_flush() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut saves = start(open(dir.path())?, &[0; 16]);
        for _ in 0..=30 {
            saves.frame(media(&[9; 16]));
        }
        // Dropping joins the writer, which has the commit queued.
        drop(saves);
        let directory = open(dir.path())?;
        assert_eq!(directory.loaded().get(Medium::SaveRam), Some(&[9; 16][..]));
        Ok(())
    }

    fn os_error(code: i32) -> anyhow::Error {
        anyhow::Error::new(io::Error::from_raw_os_error(code))
    }

    #[test]
    fn a_full_storage_or_quota_is_no_space_through_any_context() {
        for code in [libc::ENOSPC, libc::EDQUOT] {
            let error = os_error(code)
                .context("cannot write the generation")
                .context("cannot commit");
            assert_eq!(SaveError::of(&error), SaveError::NoSpace);
        }
    }

    #[test]
    fn any_other_cause_is_a_failure() {
        assert_eq!(SaveError::of(&os_error(libc::EIO)), SaveError::Failed);
        assert_eq!(
            SaveError::of(&anyhow::anyhow!("no space left on device")),
            SaveError::Failed
        );
    }

    #[test]
    fn a_failed_sync_of_the_core_files_is_reported_until_the_game_ends() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut saves = start(open(dir.path())?, &[0; 16]);
        // Opening a link to itself fails with ELOOP, for root too.
        let unsyncable = core_directory(dir.path()).join("card");
        std::os::unix::fs::symlink("card", &unsyncable)?;
        assert!(saves.flush(media(&[1; 16])).is_err());
        assert_eq!(saves.error(), Some(SaveError::Failed));
        std::fs::remove_file(&unsyncable)?;
        assert!(saves.flush(media(&[2; 16])).is_err());
        assert_eq!(saves.error(), Some(SaveError::Failed));
        Ok(())
    }

    #[test]
    fn a_flush_whose_commit_fails_still_syncs_the_core_files() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut saves = start(open(dir.path())?, &[0; 16]);
        std::fs::create_dir_all(dir.path().join("save.0/occupied"))?;
        let unsyncable = core_directory(dir.path()).join("card");
        std::os::unix::fs::symlink("card", &unsyncable)?;
        assert!(saves.flush(media(&[1; 16])).is_err());
        std::fs::remove_dir_all(dir.path().join("save.0"))?;
        std::fs::remove_file(&unsyncable)?;
        // The commit succeeds now; what the first flush found out about the
        // core's files stays.
        assert!(saves.sync().is_err());
        assert_eq!(saves.error(), Some(SaveError::Failed));
        Ok(())
    }

    #[test]
    fn a_failed_commit_is_reported_and_cleared_by_the_retry() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (changed, notices) = calloop::channel::channel();
        let mut saves = start(SaveDirectory::open(dir.path(), changed)?, &[0; 16]);
        let blocker = dir.path().join("save.0/occupied");
        std::fs::create_dir_all(&blocker)?;
        assert!(saves.flush(media(&[1; 16])).is_err());
        assert_eq!(saves.error(), Some(SaveError::Failed));
        std::fs::remove_dir_all(dir.path().join("save.0"))?;
        saves.flush(media(&[1; 16]))?;
        assert_eq!(saves.error(), None);
        drop(saves);
        let mut changes = 0;
        while notices.try_recv().is_ok() {
            changes += 1;
        }
        assert_eq!(changes, 2);
        Ok(())
    }
}
