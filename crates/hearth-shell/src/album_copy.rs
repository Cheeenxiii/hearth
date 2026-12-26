//! Copies pictures and clips of the album to a USB drive, off the UI thread, and
//! reports as it goes (`docs/adr/0086-pictures-and-clips-of-games.md`).
//!
//! The drive is mounted to be written for the time of the copy only
//! ([`drives::write`]). One copy runs at a time; its thread has an idle I/O
//! priority, so that a game played meanwhile is not slowed.

use std::fs::File;
use std::io;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use async_channel::{Receiver, Sender};
use async_io::block_on;
use hearth_album::{Album, CivilTime, Copied, CopyError, Entry};
use hearth_library::{Interrupt, Interruption, REMOVAL_REPORTED_WITHIN};
use tracing::{error, info, warn};

use crate::bridge::clock::civil_time;
use crate::drives::{self, DriveId, Hold, WriteError};
use crate::importer::Throttle;
use crate::io_priority;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Command {
    /// Copies `entries` to the folder [`hearth_album::DRIVE_FOLDER`] of the
    /// drive. [`Report::Finished`] answers it, always. Until then, nothing may
    /// start to read the drive: no scan, import nor update.
    Copy {
        drive: DriveId,
        entries: Vec<Entry>,
        /// The time zone of the console, "Europe/Paris", for the names of the
        /// files.
        zone: String,
    },
    /// Stops the copy. The files already on the drive stay.
    Stop,
}

/// What a copy reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// `copied` of `total` bytes are on the drive. The first one tells that the
    /// drive is ready to be written: until then, the copy waits for what reads
    /// it.
    Progress {
        copied: u64,
        total: u64,
    },
    Finished(Finished),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finished {
    pub result: Result<Copied, Failure>,
    /// Whether the drive can be taken away, or is gone. False when something
    /// kept it from being mounted read-only again: the files copied are safe
    /// all the same, but the player should turn the console off first.
    pub can_be_removed: bool,
}

/// Why a copy ended early. The files written before stay on the drive, whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// Something reads the drive, such as a scan or an app. Nothing was
    /// written.
    Busy,
    /// The drive, or its file system, cannot be written to.
    ReadOnly,
    /// The files do not fit on the drive.
    NoRoom,
    Interrupted(Interruption),
    /// The drive, the album or the system failed; the journal says how.
    Failed,
}

impl From<WriteError> for Failure {
    fn from(error: WriteError) -> Self {
        match error {
            WriteError::Gone => Self::Interrupted(Interruption::DriveRemoved),
            WriteError::Busy => Self::Busy,
            WriteError::ReadOnly => Self::ReadOnly,
            WriteError::Failed => Self::Failed,
        }
    }
}

pub struct AlbumCopier<R, A> {
    album: Album,
    /// To the one that follows the drives.
    holds: Sender<Hold>,
    report: R,
    /// Keeps the console awake until what it returns is dropped.
    stay_awake: A,
    /// Ends the last copy.
    copy: Option<Arc<Interrupt>>,
}

impl<R, A, H> AlbumCopier<R, A>
where
    R: Fn(Report) + Clone + Send + 'static,
    A: Fn() -> H + Clone + Send + 'static,
{
    pub fn new(album: Album, holds: Sender<Hold>, report: R, stay_awake: A) -> Self {
        Self {
            album,
            holds,
            report,
            stay_awake,
            copy: None,
        }
    }

    /// Serves commands until the channel closes.
    pub async fn serve(mut self, commands: Receiver<Command>) {
        while let Ok(command) = commands.recv().await {
            self.execute(command);
        }
    }

    fn execute(&mut self, command: Command) {
        match command {
            Command::Copy {
                drive,
                entries,
                zone,
            } => self.copy(drive, entries, zone),
            Command::Stop => {
                if let Some(copy) = &self.copy {
                    copy.stop();
                }
            }
        }
    }

    fn copy(&mut self, drive: DriveId, entries: Vec<Entry>, zone: String) {
        let interrupt = Arc::new(Interrupt::new());
        self.copy = Some(Arc::clone(&interrupt));
        let (album, holds) = (self.album.clone(), self.holds.clone());
        let report = self.report.clone();
        let stay_awake = self.stay_awake.clone();
        let failed = report.clone();
        let spawned = thread::Builder::new()
            .name("album copy".into())
            .spawn(move || {
                if let Err(error) = io_priority::set_idle() {
                    warn!(%error, "the copy runs at the normal I/O priority");
                }
                let awake = stay_awake();
                let finished = match block_on(drives::write(drive, Arc::clone(&interrupt), &holds))
                {
                    Ok(writable) => {
                        let result =
                            write(&album, &entries, &writable.at, &zone, &interrupt, &report);
                        Finished {
                            result,
                            can_be_removed: block_on(writable.give_back()),
                        }
                    }
                    Err(error) => Finished {
                        result: Err(error.into()),
                        can_be_removed: true,
                    },
                };
                drop(awake);
                info!(
                    result = ?finished.result,
                    can_be_removed = finished.can_be_removed,
                    "copy of the album finished"
                );
                report(Report::Finished(finished));
            });
        if let Err(error) = spawned {
            error!(%error, "cannot start to copy the album");
            failed(Report::Finished(Finished {
                result: Err(Failure::Failed),
                can_be_removed: true,
            }));
        }
    }
}

/// Copies `entries` to the drive mounted at `at`, until `interrupt` is set.
fn write(
    album: &Album,
    entries: &[Entry],
    at: &Path,
    zone: &str,
    interrupt: &Interrupt,
    report: &impl Fn(Report),
) -> Result<Copied, Failure> {
    let mut throttle = Throttle::default();
    let mut progress = |progress: hearth_album::Progress| {
        if interrupt.get().is_some() {
            return ControlFlow::Break(());
        }
        let hearth_album::Progress { copied, total } = progress;
        if copied == total || throttle.ready() {
            report(Report::Progress { copied, total });
        }
        ControlFlow::Continue(())
    };
    let copied = album
        .copy(entries, at, &|moment| local(zone, moment), &mut progress)
        .and_then(|copied| {
            sync_file_system(at).map_err(CopyError::Drive)?;
            Ok(copied)
        });
    copied.map_err(|error| {
        warn!(%error, "the album was not copied whole");
        // A drive that goes fails, or turns read-only, before udisks2 reports it.
        let interruption = match error {
            CopyError::Stopped => interrupt.get(),
            CopyError::ReadOnly | CopyError::Drive(_) => interrupt.wait(REMOVAL_REPORTED_WITHIN),
            CopyError::NoRoom | CopyError::Album(_) => None,
        };
        match (interruption, error) {
            (Some(interruption), _) => Failure::Interrupted(interruption),
            (None, CopyError::NoRoom) => Failure::NoRoom,
            (None, CopyError::ReadOnly) => Failure::ReadOnly,
            (None, _) => Failure::Failed,
        }
    })
}

/// Writes all that the file system of `at` still holds in memory.
fn sync_file_system(at: &Path) -> io::Result<()> {
    Ok(rustix::fs::syncfs(File::open(at)?)?)
}

/// The date and time of `moment` in a time zone.
fn local(zone: &str, moment: SystemTime) -> CivilTime {
    let since = moment.duration_since(UNIX_EPOCH).unwrap_or_default();
    let civil = civil_time(zone, i64::try_from(since.as_millis()).unwrap_or(i64::MAX));
    CivilTime {
        year: u64::try_from(civil.year).unwrap_or(0),
        month: civil.month,
        day: civil.day,
        hour: civil.hour,
        minute: civil.minute,
        second: civil.second,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use hearth_album::{DRIVE_FOLDER, Picture};
    use hearth_games::GameId;
    use hearth_test_inputplumber::SystemBus;
    use hearth_test_udisks::{FakeDrive, FakeUdisks};
    use tempfile::TempDir;

    use super::*;
    use crate::drives::Drive;
    use crate::drives::tests::{TIMEOUT, USB, follow_and_hold};

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    /// A console with two pictures in its album and a drive.
    struct Console {
        dir: TempDir,
        _bus: SystemBus,
        udisks: Arc<FakeUdisks>,
        drives: mpsc::Receiver<Vec<Drive>>,
        holds: Sender<Hold>,
        album: Album,
        entries: Vec<Entry>,
        drive: Drive,
    }

    impl Console {
        fn new() -> TestResult<Self> {
            let dir = tempfile::tempdir()?;
            let bus = SystemBus::start(dir.path())?;
            let udisks = FakeUdisks::start(bus.address())?;
            let mounts_at = dir.path().join("drive");
            fs::create_dir(&mounts_at)?;
            udisks.plug(&FakeDrive {
                mounts_at: Some(&mounts_at),
                ..USB
            })?;
            let (drives, holds) = follow_and_hold(&bus)?;
            let found = drives.recv_timeout(TIMEOUT)?;
            let [drive] = found.as_slice() else {
                return Err(format!("{found:?}").into());
            };
            let album = Album::open(&dir.path().join("album"))?;
            let picture = Picture::new(2, 2, vec![9; 16]).ok_or("not a picture")?;
            let entries = ["Zelda", "Metroid"].map(|title| {
                let taken_at = UNIX_EPOCH + Duration::from_secs(1_798_234_819);
                let game = GameId::from_digest([title.len() as u8; 32]);
                album.save_picture(game, title, taken_at, &picture)
            });
            Ok(Self {
                drive: drive.clone(),
                entries: entries.into_iter().collect::<Result<_, _>>()?,
                dir,
                _bus: bus,
                udisks: Arc::new(udisks),
                drives,
                holds,
                album,
            })
        }

        /// Copies the album to the drive; how that ends. `on_progress` runs at each step, on
        /// the thread that copies. The console is kept awake meanwhile.
        fn copy(
            &self,
            on_progress: impl Fn() + Clone + Send + 'static,
        ) -> mpsc::Receiver<Finished> {
            let (sender, reports) = mpsc::channel();
            let awake = Arc::new(AtomicBool::new(false));
            let is_awake = Arc::clone(&awake);
            let report = move |report| {
                assert_eq!(
                    is_awake.load(Ordering::SeqCst),
                    matches!(report, Report::Progress { .. })
                );
                match report {
                    Report::Progress { .. } => on_progress(),
                    // The test may have ended.
                    Report::Finished(finished) => drop(sender.send(finished)),
                }
            };
            let stay_awake = move || Awake::new(&awake);
            let mut copier =
                AlbumCopier::new(self.album.clone(), self.holds.clone(), report, stay_awake);
            copier.execute(Command::Copy {
                drive: self.drive.id,
                entries: self.entries.clone(),
                zone: "Europe/Paris".into(),
            });
            reports
        }

        fn folder(&self) -> PathBuf {
            self.dir.path().join("drive").join(DRIVE_FOLDER)
        }

        /// The drive stayed as it was for the state.
        fn assert_quiet(&self) {
            let report = self.drives.recv_timeout(Duration::from_millis(200));
            assert_eq!(report, Err(mpsc::RecvTimeoutError::Timeout));
        }
    }

    /// Keeps the console awake while it lives.
    struct Awake(Arc<AtomicBool>);

    impl Awake {
        fn new(awake: &Arc<AtomicBool>) -> Self {
            awake.store(true, Ordering::SeqCst);
            Self(Arc::clone(awake))
        }
    }

    impl Drop for Awake {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }

    #[test]
    fn a_copy_leaves_the_drive_read_only_and_the_state_undisturbed() -> TestResult {
        let console = Console::new()?;
        let finished = console.copy(|| ()).recv_timeout(TIMEOUT)?;
        let copied = Copied {
            written: 2,
            already_there: 0,
        };
        assert_eq!(finished.result, Ok(copied));
        assert!(finished.can_be_removed);
        let folder = console.folder();
        for title in ["Zelda", "Metroid"] {
            let name = format!("{title} 2026-12-25 22.40.19.png");
            assert!(folder.join(&name).exists(), "{name}");
        }
        assert_eq!(console.udisks.mounts(USB.name)?, ["ro", "rw", "ro"]);
        console.assert_quiet();
        Ok(())
    }

    #[test]
    fn a_drive_pulled_out_ends_the_copy() -> TestResult {
        let console = Console::new()?;
        let udisks = Arc::clone(&console.udisks);
        let (gone, is_gone) = async_channel::bounded(1);
        let copy = console.copy(move || {
            // At the first step; the next one finds the drive gone.
            if udisks.unplug(USB.name).is_ok() {
                let _ = is_gone.recv_blocking();
            }
        });
        assert_eq!(console.drives.recv_timeout(TIMEOUT)?, []);
        gone.send_blocking(())?;
        let finished = copy.recv_timeout(TIMEOUT)?;
        assert_eq!(
            finished.result,
            Err(Failure::Interrupted(Interruption::DriveRemoved))
        );
        assert!(finished.can_be_removed);
        assert_eq!(fs::read_dir(console.folder())?.count(), 0);
        Ok(())
    }

    #[test]
    fn a_drive_that_refuses_to_be_written_is_mounted_again() -> TestResult {
        let console = Console::new()?;
        console.udisks.refuse(USB.name, Some("rw"))?;
        let finished = console.copy(|| ()).recv_timeout(TIMEOUT)?;
        assert_eq!(finished.result, Err(Failure::ReadOnly));
        assert!(finished.can_be_removed);
        assert_eq!(console.udisks.mounts(USB.name)?, ["ro", "ro"]);
        console.assert_quiet();
        Ok(())
    }

    #[test]
    fn a_drive_that_is_gone_is_not_written_to() -> TestResult {
        let console = Console::new()?;
        console.udisks.unplug(USB.name)?;
        assert_eq!(console.drives.recv_timeout(TIMEOUT)?, []);
        let finished = console.copy(|| ()).recv_timeout(TIMEOUT)?;
        assert_eq!(
            finished.result,
            Err(Failure::Interrupted(Interruption::DriveRemoved))
        );
        Ok(())
    }

    #[test]
    fn a_copy_stopped_gives_the_drive_back() -> TestResult {
        let console = Console::new()?;
        let interrupt = Arc::new(Interrupt::new());
        interrupt.stop();
        let writable = block_on(drives::write(
            console.drive.id,
            Arc::clone(&interrupt),
            &console.holds,
        ))?;
        let result = write(
            &console.album,
            &console.entries,
            &writable.at,
            "UTC",
            &interrupt,
            &|report| panic!("{report:?}"),
        );
        assert_eq!(result, Err(Failure::Interrupted(Interruption::Stopped)));
        assert!(block_on(writable.give_back()));
        console.assert_quiet();
        Ok(())
    }

    #[test]
    fn the_time_in_a_name_is_that_of_the_console() {
        let summer = UNIX_EPOCH + Duration::from_secs(1_783_000_000);
        assert_eq!(local("UTC", summer), CivilTime::utc(summer));
        let two_hours = Duration::from_secs(2 * 3600);
        assert_eq!(
            local("Europe/Paris", summer),
            CivilTime::utc(summer + two_hours)
        );
    }
}
