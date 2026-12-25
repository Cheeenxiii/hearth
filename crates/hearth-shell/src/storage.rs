//! Measures what fills the console's storage, deletes saves, and looks after the
//! drives that keep games, off the UI thread.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_channel::{Receiver, Sender};
use hearth_games::{GameId, ProfileId, SystemId};
use hearth_library::{Game, GamesDrive, GamesDriveId, Library, Place, Usage};
use hearth_system::{bus, system_units};
use tracing::{error, info};

use crate::drives::{self, Hold};
use crate::installation::Disk;

/// What the state asks, done one at a time, in order.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Command {
    /// [`Report::Measured`] answers it.
    Measure,
    /// Deletes what a profile saved of a game that is not on the console.
    /// [`Report::Measured`] answers it.
    DeleteSave { profile: ProfileId, game: GameId },
    /// Erases a disk to keep games on it.
    Prepare(Disk),
    /// Records a drive prepared and mounted, unless it holds games.
    Add {
        id: GamesDriveId,
        at: PathBuf,
        model: String,
        size: u64,
    },
    /// A drive is mounted.
    Connect { id: GamesDriveId, at: PathBuf },
    /// A drive is not mounted any more.
    Disconnect(GamesDriveId),
    /// Unmounts a drive, on this disk.
    Eject { id: GamesDriveId, disk: Disk },
    /// Forgets a drive that is not connected, with its games.
    Forget(GamesDriveId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    SaveNotDeleted,
    /// `None` when the storage could not be read.
    Measured(Option<Usage>),
    Drive(DriveReport),
}

/// About the drives that keep games.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriveReport {
    /// Those that the console prepared, after each change of them.
    Known(Vec<GamesDrive>),
    /// The games of a drive are within reach.
    Connected {
        id: GamesDriveId,
        games: Vec<Game>,
    },
    /// The games of a drive that is connected cannot be read.
    Unreadable(GamesDriveId),
    /// The disk is erased: its file system is about to be mounted.
    Prepared,
    NotPrepared,
    /// It can be taken away.
    Ejected,
    NotEjected(GamesDriveId),
    NotForgotten,
}

type OpenDrive = fn(&GamesDriveId, &Path) -> io::Result<File>;

/// What the commands work with.
pub struct Storage {
    pub library: Arc<Library>,
    /// The systems whose games the console runs.
    pub systems: Arc<[SystemId]>,
    /// Keeps the file systems of a disk from being mounted while it is erased.
    pub holds: Sender<Hold>,
    /// Opens the root directory of a drive, unless another is at the path.
    pub open_drive: OpenDrive,
}

/// Reports the drives, then runs the `commands` one at a time.
pub async fn serve<R>(storage: Storage, commands: Receiver<Command>, report: R)
where
    R: Fn(Report) + Clone + Send + 'static,
{
    off_thread(&storage.library, &report, report_drives).await;
    while let Ok(command) = commands.recv().await {
        execute(&storage, command, &report).await;
    }
}

async fn execute<R>(storage: &Storage, command: Command, report: &R)
where
    R: Fn(Report) + Clone + Send + 'static,
{
    let library = &storage.library;
    match command {
        Command::Measure => off_thread(library, report, report_usage).await,
        Command::DeleteSave { profile, game } => {
            off_thread(library, report, move |library, report| {
                delete_save(library, profile, game, report);
            })
            .await;
        }
        Command::Prepare(disk) => report(Report::Drive(prepare(&disk, &storage.holds).await)),
        Command::Add {
            id,
            at,
            model,
            size,
        } => {
            let open = storage.open_drive;
            off_thread(library, report, move |library, report| {
                let recorded = open(&id, &at)
                    .map_err(Into::into)
                    .and_then(|root| library.add_drive(&id, &root, &model, size));
                match recorded {
                    Ok(true) => info!(drive = %id, "drive for games recorded"),
                    Ok(false) => info!(drive = %id, "drive with games that are not known"),
                    Err(error) => error!(drive = %id, %error, "cannot record a drive for games"),
                }
                report_drives(library, report);
            })
            .await;
        }
        Command::Connect { id, at } => {
            let systems = Arc::clone(&storage.systems);
            let open = storage.open_drive;
            off_thread(library, report, move |library, report| {
                connect(library, open, &systems, id, &at, report);
            })
            .await;
        }
        Command::Disconnect(id) => {
            library.disconnect_drive(&id);
            off_thread(library, report, report_drives).await;
        }
        Command::Eject { id, disk } => {
            library.disconnect_drive(&id);
            off_thread(library, report, report_drives).await;
            report(Report::Drive(eject(id, &disk).await));
        }
        Command::Forget(id) => {
            off_thread(library, report, move |library, report| {
                forget(library, id, report);
            })
            .await;
        }
    }
}

/// Runs `work`, which reads and writes files.
async fn off_thread<R, F>(library: &Arc<Library>, report: &R, work: F)
where
    R: Fn(Report) + Clone + Send + 'static,
    F: FnOnce(&Library, &R) + Send + 'static,
{
    let (library, report) = (Arc::clone(library), report.clone());
    blocking::unblock(move || work(&library, &report)).await;
}

async fn eject(id: GamesDriveId, disk: &Disk) -> DriveReport {
    match drives::unmount(disk).await {
        Ok(()) => DriveReport::Ejected,
        Err(error) => {
            error!(disk = disk.name, %error, "cannot eject a drive");
            DriveReport::NotEjected(id)
        }
    }
}

/// Erases a disk, which nothing mounts meanwhile.
async fn prepare(disk: &Disk, holds: &Sender<Hold>) -> DriveReport {
    let result = erase(disk, holds).await;
    let release = Hold::Release {
        drive: disk.drive.clone(),
        erased: result.is_ok(),
    };
    if holds.send(release).await.is_err() {
        error!("nothing follows the drives any more");
    }
    match result {
        Ok(()) => {
            info!(disk = disk.name, "disk prepared for games");
            DriveReport::Prepared
        }
        Err(error) => {
            error!(disk = disk.name, %error, "cannot prepare a disk for games");
            DriveReport::NotPrepared
        }
    }
}

async fn erase(disk: &Disk, holds: &Sender<Hold>) -> Result<(), system_units::Error> {
    drives::hold(disk, holds).await?;
    drives::unmount(disk).await?;
    let unit = format!("hearth-prepare-drive@{}.service", disk.name);
    system_units::run(&bus::system_waiting(None).await?, &unit).await
}

fn delete_save(library: &Library, profile: ProfileId, game: GameId, report: &impl Fn(Report)) {
    if let Err(error) = library.delete_save(&profile, &game) {
        error!(%profile, %game, %error, "cannot delete a save");
        report(Report::SaveNotDeleted);
    }
    report_usage(library, report);
}

fn connect(
    library: &Library,
    open: OpenDrive,
    systems: &[SystemId],
    id: GamesDriveId,
    at: &Path,
    report: &impl Fn(Report),
) {
    let connected = open(&id, at)
        .map_err(Into::into)
        .and_then(|root| library.connect_drive(&id, at, root))
        .and_then(|connected| connected.then(|| library.games()).transpose());
    report_drives(library, report);
    match connected {
        Ok(Some(mut games)) => {
            info!(drive = %id, "drive for games connected");
            games.retain(|game| game.place == Place::Drive(id) && systems.contains(&game.system));
            report(Report::Drive(DriveReport::Connected { id, games }));
        }
        Ok(None) => {}
        Err(error) => {
            error!(drive = %id, %error, "cannot read a drive for games");
            // One that went meanwhile is not damaged.
            if open(&id, at).is_ok() {
                report(Report::Drive(DriveReport::Unreadable(id)));
            }
        }
    }
}

fn forget(library: &Library, id: GamesDriveId, report: &impl Fn(Report)) {
    match library.forget_drive(&id) {
        Ok(true) => info!(drive = %id, "drive for games forgotten"),
        Ok(false) => {}
        Err(error) => {
            error!(drive = %id, %error, "cannot forget a drive for games");
            report(Report::Drive(DriveReport::NotForgotten));
        }
    }
    report_drives(library, report);
}

fn report_usage(library: &Library, report: &impl Fn(Report)) {
    let usage = library
        .usage()
        .inspect_err(|error| error!(%error, "cannot measure the console's storage"));
    report(Report::Measured(usage.ok()));
}

fn report_drives(library: &Library, report: &impl Fn(Report)) {
    match library.drives() {
        Ok(drives) => report(Report::Drive(DriveReport::Known(drives))),
        Err(error) => error!(%error, "cannot list the drives for games"),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc;

    use async_io::block_on;

    use super::*;

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    fn storage(dir: &Path) -> TestResult<Storage> {
        let catalog = dir.join("catalog");
        let reader = Path::new(hearth_library::DISC_READER);
        Ok(Storage {
            library: Arc::new(Library::open(dir, &catalog, reader)?),
            systems: [SystemId::Gba].into(),
            holds: async_channel::unbounded().0,
            open_drive: |_, path| File::open(path),
        })
    }

    /// What `command` reports.
    fn run(storage: &Storage, command: Command) -> Vec<Report> {
        let (sender, reports) = mpsc::channel();
        block_on(execute(storage, command, &move |report| {
            let _ = sender.send(report);
        }));
        reports.iter().collect()
    }

    #[test]
    fn a_save_is_measured_then_deleted() -> TestResult {
        let dir = tempfile::tempdir()?;
        let storage = storage(dir.path())?;
        let library = &storage.library;
        let profile = library.create_profile("")?.id;
        let game = GameId::from_digest([1; 32]);
        let save = library.create_save_dir(&profile, &game)?.ok_or("no save")?;
        fs::write(save.join("save.0"), [0; 100])?;
        let measure = |command| match run(&storage, command).as_slice() {
            [Report::Measured(Some(usage))] => Ok(usage.clone()),
            other => Err(format!("{other:?}")),
        };
        let usage = measure(Command::Measure)?;
        assert!(usage.free < usage.total);
        let sizes: Vec<_> = usage.saves.iter().map(|save| save.size).collect();
        assert_eq!(sizes, [100]);
        assert!(
            measure(Command::DeleteSave { profile, game })?
                .saves
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn a_drive_is_added_connected_and_forgotten() -> TestResult {
        let dir = tempfile::tempdir()?;
        let drive = tempfile::tempdir()?;
        let storage = storage(dir.path())?;
        let id: GamesDriveId = "0c2ff6b7-4b1c-4e1a-9d2e-1f0a5c3b7d90".parse()?;
        let known = |connected| {
            Report::Drive(DriveReport::Known(vec![GamesDrive {
                id,
                model: "Fast".into(),
                size: 64,
                connected,
            }]))
        };
        let add = Command::Add {
            id,
            at: drive.path().into(),
            model: "Fast".into(),
            size: 64,
        };
        assert_eq!(run(&storage, add), [known(false)]);
        let connect = Command::Connect {
            id,
            at: drive.path().into(),
        };
        let games = Vec::new();
        let connected = Report::Drive(DriveReport::Connected { id, games });
        assert_eq!(run(&storage, connect), [known(true), connected]);
        assert_eq!(run(&storage, Command::Forget(id)), [known(true)]);
        assert_eq!(run(&storage, Command::Disconnect(id)), [known(false)]);
        assert_eq!(
            run(&storage, Command::Forget(id)),
            [Report::Drive(DriveReport::Known(Vec::new()))]
        );
        Ok(())
    }
}
