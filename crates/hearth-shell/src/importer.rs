//! Reads the USB drives for games, copies the chosen ones into the library
//! and deletes those that the player removes, off the UI thread, and reports
//! as it goes.
//!
//! Each connected drive is scanned on a thread of its own, once it is
//! mounted, and again when the state asks. One import runs at a time; its
//! thread has an idle I/O priority, so that a game played meanwhile is not
//! slowed. A drive that goes interrupts what reads it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use hearth_games::{GameId, SystemId};
use hearth_library::{
    Additions, Candidate, DriveContents, FoundRecipe, Game, ImportEvent, ImportReport, Interrupt,
    Interruption, Library, NotImported, Place, Reason, Transfer,
};
use tracing::{error, info, warn};

use crate::drives::DriveId;
use crate::installers;
use crate::io_priority;
use crate::recipes::Subject;
use crate::state::{Input, ScanId};
use crate::throttle::{PROGRESS_INTERVAL, Throttle};

/// What a scan found on a drive.
#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    pub scan: ScanId,
    pub contents: DriveContents,
}

impl Found {
    pub fn holds_something(&self) -> bool {
        !self.contents.games.is_empty() || !self.contents.recipes.is_empty()
    }
}

#[derive(Debug, Clone)]
pub enum Command {
    /// Scans the drive, whose file systems are at `mounts`.
    Scan {
        drive: DriveId,
        scan: ScanId,
        mounts: Vec<PathBuf>,
    },
    /// The drive is gone.
    Forget(DriveId),
    /// Imports `games`, in their order.
    Import {
        drive: DriveId,
        games: Arc<[Candidate]>,
        /// Where the new ones go.
        place: Place,
        /// The label of the drive; empty without one.
        label: String,
    },
    /// The drive that the import copies to went.
    PlaceGone,
    /// Stops the import.
    Stop,
    /// Removes a game that has no unit from the console.
    Remove(GameId),
    Version(VersionCommand),
    /// The games that are open now; none while that is not known.
    GamesOpen(Option<Vec<GameId>>),
    ReadFreeSpace,
}

/// What the player asks of the versions of a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VersionCommand {
    /// Tells what was added to it. `Report::Additions` answers it.
    Read(GameId),
    /// Gives it the files of its previous version. `Report::WentBack` answers it.
    GoBack(GameId),
    /// `Report::PreviousDeleted` answers it.
    DeletePrevious(GameId),
}

/// What the importer reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// The scan of the drive has examined `files` files so far.
    Checked {
        drive: DriveId,
        scan: ScanId,
        files: u64,
    },
    /// The scan of the drive ended; none when it cannot be read.
    Scanned {
        drive: DriveId,
        scan: ScanId,
        found: Option<Arc<Found>>,
    },
    /// Bytes free in each place for games that is connected.
    FreeSpace(Vec<(Place, u64)>),
    /// The import copies its `index`th game (from 0).
    Copying {
        index: usize,
    },
    /// `copied` of the import's `total` bytes are copied, `kept` of which by
    /// an earlier import that was cut short.
    Progress {
        copied: u64,
        kept: u64,
        total: u64,
    },
    /// A game is in the library.
    Imported(Game),
    /// Something goes into this game, whose files change until `Updated` or `Left`.
    Updating(GameId),
    /// The game has what the import added to it.
    Updated(Game),
    /// Nothing was added to the game after all.
    Left(GameId),
    /// The installer of a game of the import waits for the player, in the transfers.
    Held(Transfer),
    Finished(ImportReport),
    /// The removal of a game ended. It comes in order with `Imported`: either
    /// says what the library holds from then on.
    Removed {
        id: GameId,
        /// The game, when it could not be removed.
        kept: Option<Game>,
    },
    /// What was added to a game; none when that cannot be read.
    Additions {
        id: GameId,
        additions: Option<Additions>,
    },
    /// The game as it is in its previous version; none when it could not go back.
    WentBack {
        id: GameId,
        game: Option<Game>,
    },
    PreviousDeleted {
        id: GameId,
        deleted: bool,
    },
}

/// The games the last scan of each connected drive found, for the thread
/// that loads their covers: the state, which says what shows, names them by
/// scan and position.
#[derive(Debug, Clone, Default)]
pub struct Finds(Arc<Mutex<BTreeMap<DriveId, Arc<Found>>>>);

impl Finds {
    #[cfg(test)]
    pub(crate) fn of(drives: impl IntoIterator<Item = (DriveId, Arc<Found>)>) -> Self {
        Self(Arc::new(Mutex::new(drives.into_iter().collect())))
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<DriveId, Arc<Found>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The image file of the cover of the game at `index` in the scan
    /// `scan`; none without one, or once another scan replaced that one.
    /// Reads the drive.
    pub fn cover(&self, scan: ScanId, index: usize) -> Option<Vec<u8>> {
        self.scanned(scan)?.contents.games.get(index)?.read_cover()
    }

    /// The image file of the cover of the recipe at `index` in the scan `scan`,
    /// as that of a game.
    pub fn recipe_cover(&self, scan: ScanId, index: usize) -> Option<Vec<u8>> {
        self.scanned(scan)?
            .contents
            .recipes
            .get(index)?
            .read_cover()
    }

    /// Whether the drive of this scan is still connected, and was not read again.
    pub fn has(&self, scan: ScanId) -> bool {
        self.scanned(scan).is_some()
    }

    /// The recipe that a transfer asks for, on the connected drive that brings the most of
    /// what it needs.
    pub fn recipe(&self, subject: &Subject) -> Option<(ScanId, FoundRecipe)> {
        let finds = self.lock();
        let recipes = finds.values().flat_map(|found| {
            let recipes = found.contents.recipes.iter();
            recipes.map(|recipe| (found.scan, recipe))
        });
        recipes
            .filter(|(_, recipe)| subject.is_in(recipe))
            .max_by_key(|(_, recipe)| recipe.brings(&subject.files))
            .map(|(scan, recipe)| (scan, recipe.clone()))
    }

    fn scanned(&self, scan: ScanId) -> Option<Arc<Found>> {
        self.lock()
            .values()
            .find(|found| found.scan == scan)
            .cloned()
    }
}

pub struct Importer<R, A> {
    library: Arc<Library>,
    /// The systems whose games the console runs.
    systems: Arc<[SystemId]>,
    finds: Finds,
    /// What ends the last scan of each connected drive.
    scans: BTreeMap<DriveId, Arc<Interrupt>>,
    import: Option<(DriveId, Arc<Interrupt>)>,
    /// Where the caches of the engines are.
    engines_cache: PathBuf,
    report: R,
    /// Keeps the console awake until what it returns is dropped.
    stay_awake: A,
}

impl<R, A, H> Importer<R, A>
where
    R: Fn(Input) + Clone + Send + 'static,
    A: Fn() -> H + Clone + Send + 'static,
{
    pub fn new(
        library: Arc<Library>,
        systems: Vec<SystemId>,
        finds: Finds,
        engines_cache: PathBuf,
        report: R,
        stay_awake: A,
    ) -> Self {
        Self {
            library,
            systems: systems.into(),
            finds,
            scans: BTreeMap::new(),
            import: None,
            engines_cache,
            report,
            stay_awake,
        }
    }

    /// Deletes what a crash left of an import or of a removal, and serves commands until the
    /// channel closes.
    pub async fn serve(mut self, commands: async_channel::Receiver<Command>) {
        self.clear_leftovers();
        while let Ok(command) = commands.recv().await {
            self.execute(command);
        }
    }

    fn clear_leftovers(&self) {
        let (library, report) = (Arc::clone(&self.library), self.report.clone());
        let engines_cache = self.engines_cache.clone();
        blocking::unblock(move || {
            if let Err(error) = library.clear_leftovers() {
                error!(%error, "cannot delete what a crash left in the library");
            }
            clear_caches(&library, &engines_cache);
            report_free_space(&library, &report);
        })
        .detach();
    }

    fn execute(&mut self, command: Command) {
        match command {
            Command::Scan {
                drive,
                scan,
                mounts,
            } => self.scan(drive, scan, mounts),
            Command::Forget(drive) => {
                if let Some(scan) = self.scans.remove(&drive) {
                    scan.drive_removed();
                }
                if let Some((_, import)) = self.import.as_ref().filter(|(from, _)| *from == drive) {
                    import.drive_removed();
                }
                self.finds.lock().remove(&drive);
            }
            Command::Import {
                drive,
                games,
                label,
                place,
            } => self.import(drive, games, label, place),
            Command::PlaceGone => {
                if let Some((_, import)) = &self.import {
                    import.drive_removed();
                }
            }
            Command::Stop => {
                if let Some((_, import)) = &self.import {
                    import.stop();
                }
            }
            Command::Remove(id) => {
                let (library, report) = (Arc::clone(&self.library), self.report.clone());
                let engines_cache = self.engines_cache.clone();
                blocking::unblock(move || {
                    let removed = library.remove(&id, |removed| {
                        let kept = match removed {
                            Ok(_) => None,
                            Err(_) => library.game(&id).unwrap_or_else(|error| {
                                error!(game = %id, %error, "cannot read the game");
                                None
                            }),
                        };
                        report(Input::Import(Report::Removed { id, kept }));
                    });
                    match removed {
                        Ok(_) => info!(game = %id, "game removed"),
                        Err(error) => error!(game = %id, %error, "cannot remove the game"),
                    }
                    clear_caches(&library, &engines_cache);
                    report_free_space(&library, &report);
                })
                .detach();
            }
            Command::GamesOpen(open) => {
                self.library
                    .set_open_games(open.map(|open| open.into_iter().collect()));
            }
            Command::Version(command) => {
                let (library, report) = (Arc::clone(&self.library), self.report.clone());
                blocking::unblock(move || {
                    report(Input::Import(answer(&library, command)));
                    if !matches!(command, VersionCommand::Read(_)) {
                        report_free_space(&library, &report);
                    }
                })
                .detach();
            }
            Command::ReadFreeSpace => {
                let (library, report) = (Arc::clone(&self.library), self.report.clone());
                blocking::unblock(move || report_free_space(&library, &report)).detach();
            }
        }
    }

    /// Scans `drive` in place of any scan of it under way.
    fn scan(&mut self, drive: DriveId, scan: ScanId, mounts: Vec<PathBuf>) {
        let interrupt = Arc::new(Interrupt::new());
        if let Some(before) = self.scans.insert(drive, Arc::clone(&interrupt)) {
            before.stop();
        }
        let library = Arc::clone(&self.library);
        let systems = Arc::clone(&self.systems);
        let finds = self.finds.clone();
        let report = self.report.clone();
        let failed = report.clone();
        let spawned = thread::Builder::new()
            .name("drive scan".into())
            .spawn(move || {
                let mut throttle = Throttle::new(PROGRESS_INTERVAL);
                let scanned = library.scan(&mounts, &systems, &interrupt, |files| {
                    if throttle.ready() {
                        report(Input::Import(Report::Checked { drive, scan, files }));
                    }
                });
                let found = match scanned {
                    Ok(Some(contents)) => {
                        info!(games = contents.new_games().count(), "USB drive read");
                        Some(Arc::new(Found { scan, contents }))
                    }
                    Ok(None) => return,
                    Err(error) => {
                        warn!(%error, "a USB drive cannot be read");
                        None
                    }
                };
                report_free_space(&library, &report);
                {
                    let mut finds = finds.lock();
                    // The drive went, or another scan of it began, while the
                    // lock was awaited.
                    if interrupt.get().is_some() {
                        return;
                    }
                    if let Some(found) = &found {
                        finds.insert(drive, Arc::clone(found));
                    }
                }
                report(Input::Import(Report::Scanned { drive, scan, found }));
            });
        if let Err(error) = spawned {
            error!(%error, "cannot start to scan a USB drive");
            failed(Input::Import(Report::Scanned {
                drive,
                scan,
                found: None,
            }));
        }
    }

    fn import(&mut self, drive: DriveId, games: Arc<[Candidate]>, label: String, place: Place) {
        let interrupt = Arc::new(Interrupt::new());
        // The drive may have gone since the state asked.
        if !self.scans.contains_key(&drive) {
            interrupt.drive_removed();
        }
        self.import = Some((drive, Arc::clone(&interrupt)));
        let library = Arc::clone(&self.library);
        let report = self.report.clone();
        let stay_awake = self.stay_awake.clone();
        let failed = report.clone();
        let spawned = thread::Builder::new().name("import".into()).spawn(move || {
            if let Err(error) = io_priority::set_idle() {
                warn!(%error, "the import runs at the normal I/O priority");
            }
            let awake = stay_awake();
            let mut throttle = Throttle::new(PROGRESS_INTERVAL);
            let mut not_held = Vec::new();
            let mut finished = library.import(&games, place, &interrupt, |event| {
                let event = match event {
                    ImportEvent::Copying { index, .. } => Report::Copying { index },
                    ImportEvent::Progress {
                        copied,
                        kept,
                        total,
                    } => {
                        if copied < total && !throttle.ready() {
                            return;
                        }
                        Report::Progress {
                            copied,
                            kept,
                            total,
                        }
                    }
                    ImportEvent::Imported(game) => Report::Imported(game.clone()),
                    ImportEvent::Updating(game) => Report::Updating(game),
                    ImportEvent::Updated(game) => Report::Updated(game.clone()),
                    ImportEvent::Left(game) => Report::Left(game),
                    ImportEvent::Held { candidate, hold } => {
                        match installers::hold(&library, candidate, hold, &label, place) {
                            Ok(Some(transfer)) => Report::Held(transfer),
                            held => {
                                error!(?held, "cannot keep an installer that needs the player");
                                not_held.push(NotImported {
                                    file: candidate.file_name(),
                                    reason: Reason::NotInstalled,
                                    game: None,
                                });
                                return;
                            }
                        }
                    }
                };
                report(Input::Import(event));
            });
            finished.not_imported.append(&mut not_held);
            drop(awake);
            report(Input::Import(Report::Finished(finished)));
        });
        if let Err(error) = spawned {
            error!(%error, "cannot start to import games");
            failed(Input::Import(Report::Finished(ImportReport {
                end: hearth_library::ImportEnd::Interrupted(Interruption::Stopped),
                imported: Vec::new(),
                updated: Vec::new(),
                already_on_console: 0,
                not_imported: Vec::new(),
            })));
        }
    }
}

/// Deletes what the engines keep for games and players that are gone. What stays, after a
/// failure, goes the next time.
pub(crate) fn clear_caches(library: &Library, engines_cache: &Path) {
    if let Err(error) = library.clear_caches(engines_cache) {
        error!(%error, "cannot clear the caches of the engines");
    }
}

/// Does what the player asks of the versions of a game, and tells what came of it.
fn answer(library: &Library, command: VersionCommand) -> Report {
    match command {
        VersionCommand::Read(id) => Report::Additions {
            id,
            additions: library
                .additions(&id)
                .inspect_err(|error| error!(game = %id, %error, "cannot tell what was added"))
                .ok(),
        },
        VersionCommand::GoBack(id) => Report::WentBack {
            id,
            game: library
                .go_back(&id)
                .inspect_err(|error| error!(game = %id, %error, "a game cannot go back"))
                .ok(),
        },
        VersionCommand::DeletePrevious(id) => Report::PreviousDeleted {
            id,
            deleted: library
                .delete_previous(&id)
                .inspect_err(|error| error!(game = %id, %error, "cannot delete a version"))
                .is_ok(),
        },
    }
}

fn report_free_space(library: &Library, report: &impl Fn(Input)) {
    let drives = library.drives().unwrap_or_else(|error| {
        error!(%error, "cannot list the drives for games");
        Vec::new()
    });
    let places = drives.into_iter().map(|drive| Place::Drive(drive.id));
    let free = std::iter::once(Place::Console)
        .chain(places)
        .filter_map(|place| match library.free_space(place) {
            Ok(free) => Some((place, free?)),
            Err(error) => {
                error!(?place, %error, "cannot read the free space for games");
                None
            }
        })
        .collect();
    report(Input::Import(Report::FreeSpace(free)));
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use hearth_library::ImportEnd;

    use super::*;

    type Error = Box<dyn std::error::Error>;

    /// A game on a drive.
    pub(crate) struct Finding {
        title: &'static str,
        on_console: bool,
    }

    impl Finding {
        pub(crate) fn new(title: &'static str) -> Self {
            Self {
                title,
                on_console: false,
            }
        }

        pub(crate) fn on_console(title: &'static str) -> Self {
            Self {
                title,
                on_console: true,
            }
        }
    }

    /// What the scan of a drive that holds `games` finds.
    pub(crate) fn found(games: &[Finding]) -> Result<Arc<Found>, Error> {
        let dir = tempfile::tempdir()?;
        let library = Library::open(
            dir.path(),
            &dir.path().join("catalog"),
            Path::new(hearth_library::DISC_READER),
        )?;
        let drive = [dir.path().join("drive")];
        fs::create_dir(&drive[0])?;
        let scan = || {
            let interrupt = Interrupt::new();
            let scanned = library.scan(&drive, &[SystemId::Gba], &interrupt, |_| {})?;
            Ok::<_, Error>(scanned.ok_or("the scan was interrupted")?)
        };
        for on_console in [true, false] {
            for game in games.iter().filter(|game| game.on_console == on_console) {
                let path = drive[0].join(format!("{}.gba", game.title));
                fs::write(path, game.title)?;
            }
            if on_console {
                library.import(&scan()?.games, Place::Console, &Interrupt::new(), |_| {});
            }
        }
        Ok(Arc::new(Found {
            scan: ScanId(1),
            contents: scan()?,
        }))
    }

    /// The least of a program with windows.
    fn program() -> Vec<u8> {
        let mut program = vec![0; 0x100];
        program[..2].copy_from_slice(b"MZ");
        program[0x3c] = 0x40;
        program[0x40..0x46].copy_from_slice(b"PE\0\0\x64\x86");
        program[0x40 + 92] = 2;
        program
    }

    /// What the scan of a drive finds that holds a folder of a Windows game under each of
    /// these names, each with the game of the console that it goes into.
    pub(crate) fn found_folders(folders: &[(&str, Option<GameId>)]) -> Result<Arc<Found>, Error> {
        let dir = tempfile::tempdir()?;
        let library = Library::open(
            &dir.path().join("library"),
            &dir.path().join("catalog"),
            Path::new(hearth_library::DISC_READER),
        )?;
        let drive = dir.path().join("drive");
        for (name, _) in folders {
            let folder = drive.join(name);
            fs::create_dir_all(&folder)?;
            fs::write(folder.join("game.exe"), program())?;
            fs::write(folder.join("data"), name)?;
        }
        let interrupt = Interrupt::new();
        let scanned = library.scan(&[drive], &[SystemId::Pc], &interrupt, |_| {})?;
        let mut contents = scanned.ok_or("the scan was interrupted")?;
        for game in &mut contents.games {
            let folder = folders.iter().find(|(name, _)| *name == game.title());
            let (_, into) = folder.ok_or("a game that no folder holds")?;
            game.send_to(*into);
        }
        Ok(Arc::new(Found {
            scan: ScanId(1),
            contents,
        }))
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

    /// The reports of `commands`, each run once the last ended; the console is
    /// kept awake while games are copied, and only then.
    fn run(
        library: &Arc<Library>,
        finds: &Finds,
        commands: impl IntoIterator<Item = Box<dyn FnOnce(&[Report]) -> Command>>,
    ) -> Result<Vec<Report>, Error> {
        let (sender, reports) = mpsc::channel();
        let awake = Arc::new(AtomicBool::new(false));
        let stay_awake = {
            let awake = Arc::clone(&awake);
            move || Awake::new(&awake)
        };
        let report = move |input| {
            if let Input::Import(report) = input {
                let copies = matches!(
                    report,
                    Report::Copying { .. }
                        | Report::Progress { .. }
                        | Report::Imported(_)
                        | Report::Updating(_)
                        | Report::Updated(_)
                        | Report::Left(_)
                );
                assert_eq!(awake.load(Ordering::SeqCst), copies, "{report:?}");
                // The test may have ended.
                let _ = sender.send(report);
            }
        };
        let mut importer = Importer::new(
            Arc::clone(library),
            vec![SystemId::Gba],
            finds.clone(),
            PathBuf::new(),
            report,
            stay_awake,
        );
        let mut all = Vec::new();
        for command in commands {
            importer.execute(command(&all));
            loop {
                let report = reports.recv_timeout(Duration::from_secs(10))?;
                let ended = matches!(
                    report,
                    Report::Scanned { .. }
                        | Report::Finished(_)
                        | Report::Removed { .. }
                        | Report::Additions { .. }
                        | Report::WentBack { .. }
                        | Report::PreviousDeleted { .. }
                );
                if !matches!(report, Report::Checked { .. } | Report::Progress { .. }) {
                    all.push(report);
                }
                if ended {
                    break;
                }
            }
        }
        Ok(all)
    }

    #[test]
    fn a_drive_is_scanned_then_its_chosen_games_imported() -> Result<(), Error> {
        const DRIVE: DriveId = DriveId(1);
        let dir = tempfile::tempdir()?;
        let library = Library::open(
            dir.path(),
            &dir.path().join("catalog"),
            Path::new(hearth_library::DISC_READER),
        )?;
        let library = Arc::new(library);
        let drive = dir.path().join("drive");
        fs::create_dir(&drive)?;
        fs::write(drive.join("First.gba"), "first")?;
        fs::write(drive.join("Second.gba"), "second")?;
        let finds = Finds::default();
        let mounts = vec![drive];
        let reports = run(
            &library,
            &finds,
            [
                Box::new(move |_: &[Report]| Command::Scan {
                    drive: DRIVE,
                    scan: ScanId(1),
                    mounts,
                }) as Box<dyn FnOnce(&[Report]) -> Command>,
                Box::new(|reports| Command::Import {
                    drive: DRIVE,
                    label: String::new(),
                    games: match reports.last() {
                        Some(Report::Scanned {
                            found: Some(found), ..
                        }) => found.contents.games[1..].into(),
                        _ => Arc::from([]),
                    },
                    place: Place::Console,
                }),
            ],
        )?;
        let [
            Report::FreeSpace(_),
            Report::Scanned {
                found: Some(found), ..
            },
            Report::Copying { index: 0 },
            Report::Imported(game),
            Report::Finished(finished),
        ] = reports.as_slice()
        else {
            return Err(format!("{reports:?}").into());
        };
        assert_eq!(found.contents.games.len(), 2);
        assert_eq!(game.title, "Second");
        assert_eq!(finished.imported, [game.id]);
        assert!(finds.lock().contains_key(&DRIVE));
        Ok(())
    }

    #[test]
    fn a_game_removed_leaves_the_library() -> Result<(), Error> {
        let dir = tempfile::tempdir()?;
        let library = Library::open(
            dir.path(),
            &dir.path().join("catalog"),
            Path::new(hearth_library::DISC_READER),
        )?;
        let drive = [dir.path().join("drive")];
        fs::create_dir(&drive[0])?;
        fs::write(drive[0].join("Game.gba"), "game")?;
        let scanned = library.scan(&drive, &[SystemId::Gba], &Interrupt::new(), |_| {})?;
        let games = scanned.ok_or("the scan was interrupted")?.games;
        let imported = library
            .import(&games, Place::Console, &Interrupt::new(), |_| {})
            .imported;
        let [game] = imported[..] else {
            return Err(format!("{imported:?}").into());
        };
        let library = Arc::new(library);
        let remove = Box::new(move |_: &[Report]| Command::Remove(game))
            as Box<dyn FnOnce(&[Report]) -> Command>;
        let reports = run(&library, &Finds::default(), [remove])?;
        assert!(matches!(
            reports[..],
            [Report::Removed { id, kept: None }] if id == game
        ));
        assert!(library.games()?.is_empty());
        Ok(())
    }

    #[test]
    fn a_game_takes_a_newer_version_once_closed_and_goes_back() -> Result<(), Error> {
        let dir = tempfile::tempdir()?;
        let library = Library::open(
            &dir.path().join("library"),
            &dir.path().join("catalog"),
            Path::new(hearth_library::DISC_READER),
        )?;
        let drive = [dir.path().join("drive")];
        let folder = drive[0].join("Quest");
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("quest.exe"), program())?;
        let find = |version: &str| -> Result<Arc<[Candidate]>, Error> {
            fs::write(folder.join("data"), version)?;
            let scanned = library.scan(&drive, &[SystemId::Pc], &Interrupt::new(), |_| {})?;
            Ok(scanned.ok_or("the scan was interrupted")?.games.into())
        };
        let imported = library.import(&find("one")?, Place::Console, &Interrupt::new(), |_| {});
        let [game] = imported.imported[..] else {
            return Err(format!("{imported:?}").into());
        };
        let newer = find("version two")?;
        assert_eq!(newer[0].goes_into(), Some(&game));

        let library = Arc::new(library);
        library.set_open_games(Some([game].into()));
        let command = |command: Command| {
            Box::new(move |_: &[Report]| command) as Box<dyn FnOnce(&[Report]) -> Command>
        };
        let import = || {
            command(Command::Import {
                drive: DriveId(1),
                games: Arc::clone(&newer),
                label: String::new(),
                place: Place::Console,
            })
        };
        let scan = || {
            command(Command::Scan {
                drive: DriveId(1),
                scan: ScanId(1),
                mounts: drive.to_vec(),
            })
        };
        let finds = Finds::default();
        let reports = run(&library, &finds, [scan(), import()])?;
        let Some(Report::Finished(finished)) = reports.last() else {
            return Err(format!("{reports:?}").into());
        };
        assert_eq!(finished.not_imported[0].reason, Reason::GameOpen);

        library.set_open_games(Some([].into()));
        let version = |of: fn(GameId) -> VersionCommand| command(Command::Version(of(game)));
        let reports = run(
            &library,
            &finds,
            [
                scan(),
                import(),
                version(VersionCommand::Read),
                version(VersionCommand::GoBack),
                version(VersionCommand::DeletePrevious),
            ],
        )?;
        let reports: Vec<_> = reports
            .into_iter()
            .filter(|report| !matches!(report, Report::FreeSpace(_)))
            .collect();
        let [
            Report::Scanned { .. },
            Report::Copying { index: 0 },
            Report::Updating(updating),
            Report::Updated(updated),
            Report::Finished(finished),
            Report::Additions {
                additions: Some(additions),
                ..
            },
            Report::WentBack {
                game: Some(back), ..
            },
            Report::PreviousDeleted { deleted: true, .. },
        ] = reports.as_slice()
        else {
            return Err(format!("{reports:?}").into());
        };
        assert_eq!((*updating, updated.id, back.id), (game, game, game));
        assert_eq!(finished.updated, [game]);
        assert!(additions.previous.is_some());
        assert_eq!(
            fs::read(back.reachable_files()?.content.with_file_name("data"))?,
            b"one"
        );
        Ok(())
    }

    #[test]
    fn an_import_from_a_drive_that_went_ends_at_once() -> Result<(), Error> {
        let dir = tempfile::tempdir()?;
        let library = Library::open(
            dir.path(),
            &dir.path().join("catalog"),
            Path::new(hearth_library::DISC_READER),
        )?;
        let found = found(&[Finding::new("Game")])?;
        let import = Box::new(move |_: &[Report]| Command::Import {
            drive: DriveId(1),
            label: String::new(),
            games: found.contents.games.as_slice().into(),
            place: Place::Console,
        }) as Box<dyn FnOnce(&[Report]) -> Command>;
        let reports = run(&Arc::new(library), &Finds::default(), [import])?;
        let Some(Report::Finished(finished)) = reports.last() else {
            return Err(format!("{reports:?}").into());
        };
        assert_eq!(
            finished.end,
            ImportEnd::Interrupted(Interruption::DriveRemoved)
        );
        Ok(())
    }
}
