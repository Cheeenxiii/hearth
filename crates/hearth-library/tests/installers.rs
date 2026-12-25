//! Installers of Windows games: finding them, running them, and what they leave.

use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use hearth_games::{GameId, InstallerKind, SystemId};
use hearth_library::{
    Candidate, DISC_READER, DriveContents, Game, GamesDriveId, Hold, ImportEnd, ImportEvent,
    ImportReport, InstallerFailed, InstallerRun, InstallerRunner, Interrupt, Interruption, Library,
    Need, NotInstalled, Place, Reason, TransferFailure,
};
use rustix::fs::{CWD, FileType, Mode};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

mod installer;
mod program;

use installer::{inno_setup, nsis, shortcut, write_in};
use program::program;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const SYSTEMS: &[SystemId] = &[SystemId::Gba, SystemId::Pc];

/// The first bytes of a package of Windows Installer.
const PACKAGE: &[u8] = &[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1, 0, 0];

type Run = dyn Fn(&InstallerRun<'_>, &dyn Fn() -> bool) -> TestResult<bool> + Send + Sync;

/// Runs a function in place of an installer: whether it installed.
struct Runner(Box<Run>);

impl InstallerRunner for Runner {
    fn run(
        &self,
        run: InstallerRun<'_>,
        progress: &mut dyn FnMut(u32),
        is_stopped: &dyn Fn() -> bool,
    ) -> Result<(), InstallerFailed> {
        progress(500);
        match (self.0)(&run, is_stopped) {
            Ok(true) => Ok(()),
            _ => Err(InstallerFailed::Failed),
        }
    }
}

/// Ends without installing, for this reason.
struct Fails(InstallerFailed);

impl InstallerRunner for Fails {
    fn run(
        &self,
        _: InstallerRun<'_>,
        _: &mut dyn FnMut(u32),
        _: &dyn Fn() -> bool,
    ) -> Result<(), InstallerFailed> {
        Err(self.0)
    }
}

/// Installs while the same installer is imported.
struct InstallsWhileImporting<'a>(&'a Console);

impl InstallerRunner for InstallsWhileImporting<'_> {
    fn run(
        &self,
        run: InstallerRun<'_>,
        _: &mut dyn FnMut(u32),
        _: &dyn Fn() -> bool,
    ) -> Result<(), InstallerFailed> {
        let imported = self.0.import(&Interrupt::new());
        assert!(imported.is_ok_and(|report| report.end == ImportEnd::Completed));
        assert!(matches!(lay_down(&run), Ok(true)));
        Ok(())
    }
}

/// Installs, then has the player answer the installer `other` before the library keeps the game.
struct InstallsBeforeAnother<'a> {
    console: &'a Console,
    other: &'a Candidate,
}

impl InstallerRunner for InstallsBeforeAnother<'_> {
    fn run(
        &self,
        run: InstallerRun<'_>,
        _: &mut dyn FnMut(u32),
        _: &dyn Fn() -> bool,
    ) -> Result<(), InstallerFailed> {
        assert!(matches!(lay_down(&run), Ok(true)));
        let library = &self.console.library;
        let fails = Fails(InstallerFailed::Failed);
        let answered =
            library.install_answered(self.other, Place::Console, &fails, &Interrupt::new());
        assert!(matches!(answered, Err(NotInstalled::Closed)));
        Ok(())
    }
}

struct Console {
    dir: TempDir,
    library: Library,
}

impl Console {
    /// A console whose installers do what `run` does.
    fn new(
        run: impl Fn(&InstallerRun<'_>, &dyn Fn() -> bool) -> TestResult<bool> + Send + Sync + 'static,
    ) -> TestResult<Self> {
        Self::with_runner(Runner(Box::new(run)))
    }

    fn with_runner(runner: impl InstallerRunner + 'static) -> TestResult<Self> {
        let dir = tempfile::tempdir()?;
        for name in ["drive", "hearth", "catalog"] {
            fs::create_dir(dir.path().join(name))?;
        }
        let library = Library::open(
            &dir.path().join("hearth"),
            &dir.path().join("catalog"),
            Path::new(DISC_READER),
        )?
        .with_installers(runner);
        Ok(Self { dir, library })
    }

    /// Writes files on the drive.
    fn put(&self, files: &[(&str, &[u8])]) -> TestResult {
        write_in(&self.dir.path().join("drive"), files)
    }

    fn scan(&self) -> TestResult<DriveContents> {
        let drive = self.dir.path().join("drive");
        Ok(self
            .library
            .scan(&[drive], SYSTEMS, &Interrupt::new(), |_| {})?
            .ok_or("scan interrupted")?)
    }

    fn import(&self, interrupt: &Interrupt) -> TestResult<ImportReport> {
        Ok(self
            .library
            .import(&self.scan()?.games, Place::Console, interrupt, |_| {}))
    }

    /// Imports the one game of the drive.
    fn install(&self) -> TestResult<Game> {
        let report = self.import(&Interrupt::new())?;
        let [id] = report.imported[..] else {
            return Err(format!("{report:?}").into());
        };
        Ok(self.library.game(&id)?.ok_or("no game")?)
    }

    fn incoming(&self) -> TestResult<usize> {
        let incoming = self.dir.path().join("hearth/library/incoming");
        Ok(fs::read_dir(incoming)?.count())
    }
}

const QUEST: &str = "drive_c/Program Files/Star Quest";

/// What the installer of a game leaves: the game, a tool, and what removes both.
fn lay_down(run: &InstallerRun<'_>) -> TestResult<bool> {
    let setup = run.staging_dir.join("setup");
    let folder = "Program Files/Star Quest";
    write_in(
        &setup,
        &[
            (&format!("{QUEST}/bin/Quest.exe"), &program(300)),
            (&format!("{QUEST}/Tool.exe"), &program(900)),
            (&format!("{QUEST}/unins000.exe"), &program(300)),
            ("drive_c/windows/syswow64/helper.exe", &program(300)),
            (
                "drive_c/proton_shortcuts/a.desktop",
                shortcut("Uninstall", folder, "unins000.exe").as_bytes(),
            ),
            (
                "drive_c/proton_shortcuts/b.desktop",
                shortcut("Star Quest (safe mode)", folder, "quest.exe").as_bytes(),
            ),
            (
                "drive_c/proton_shortcuts/c.desktop",
                shortcut("Star Quest", folder, "quest.exe").as_bytes(),
            ),
        ],
    )?;
    Ok(true)
}

#[test]
fn an_installed_game_starts_with_the_program_of_its_shortcut() -> TestResult {
    let seen = Arc::new(Mutex::new(None));
    let run_seen = Arc::clone(&seen);
    let console = Console::new(move |run, _| {
        let names: Vec<_> = run
            .files
            .iter()
            .filter_map(|file| file.file_name())
            .collect();
        *run_seen.lock().map_err(|_| "poisoned")? = Some((run.kind, format!("{names:?}")));
        lay_down(run)
    })?;
    let setup = inno_setup();
    console.put(&[
        ("setup_star_quest_1.2_(64bit)-2.bin", b"second"),
        ("setup_star_quest_1.2_(64bit).exe", &setup),
        ("setup_star_quest_1.2_(64bit)-1.bin", b"first"),
        ("setup_other-1.bin", b"another game's"),
    ])?;
    let found = console.scan()?;
    assert_eq!(found.refused, []);
    let [candidate] = &found.games[..] else {
        return Err(format!("{:?}", found.games).into());
    };
    assert_eq!(candidate.title(), "star quest");
    assert_eq!(candidate.size(), setup.len() as u64 + 11);

    let game = console.install()?;
    let digest = |bytes: &[u8]| <[u8; 32]>::from(Sha256::digest(bytes));
    let id = GameId::of_files(vec![digest(&setup), digest(b"first"), digest(b"second")]);
    assert_eq!(game.id, id);
    assert_eq!(
        (game.system, game.title.as_str()),
        (SystemId::Pc, "Star Quest")
    );
    assert!(game.installed);
    let dir = game
        .reachable_files()?
        .content_dir
        .clone()
        .ok_or("one file")?;
    assert!(dir.ends_with(format!("{id}/setup")));
    assert_eq!(
        game.reachable_files()?.content,
        dir.join(QUEST).join("bin/Quest.exe")
    );
    assert!(game.reachable_files()?.content.is_file());
    assert!(game.size > 1800);
    let seen = seen.lock().map_err(|_| "poisoned")?.take();
    let files = [
        "setup_star_quest_1.2_(64bit).exe",
        "setup_star_quest_1.2_(64bit)-1.bin",
        "setup_star_quest_1.2_(64bit)-2.bin",
    ];
    assert_eq!(seen, Some((InstallerKind::InnoSetup, format!("{files:?}"))));
    assert!(console.scan()?.games[0].already_on_console());
    assert_eq!(console.incoming()?, 0);
    Ok(())
}

#[test]
fn an_installed_game_is_there_after_a_restart_and_goes_whole() -> TestResult {
    let console = Console::new(|run, _| lay_down(run))?;
    console.put(&[("quest.msi", PACKAGE)])?;
    let game = console.install()?;
    let Console { dir, library } = console;
    drop(library);
    let library = Library::open(
        &dir.path().join("hearth"),
        &dir.path().join("catalog"),
        Path::new(DISC_READER),
    )?;
    assert_eq!(library.games()?, std::slice::from_ref(&game));
    assert!(library.remove(&game.id, |_| {})?);
    assert_eq!(library.games()?, []);
    assert!(
        !game
            .reachable_files()?
            .content_dir
            .clone()
            .ok_or("one file")?
            .exists()
    );
    Ok(())
}

#[test]
fn without_a_shortcut_the_folder_nearest_to_the_root_has_the_game() -> TestResult {
    let console = Console::new(|run, _| {
        write_in(
            &run.staging_dir.join("setup"),
            &[
                ("drive_c/Quest/Quest.exe", &program(300)),
                ("drive_c/Quest/Server.exe", &program(900)),
                ("drive_c/Quest/tools/deep/Editor.exe", &program(900)),
            ],
        )?;
        Ok(true)
    })?;
    console.put(&[("Old Quest-setup.exe", &nsis())])?;
    let game = console.install()?;
    assert_eq!(game.title, "Old Quest");
    assert!(
        game.reachable_files()?
            .content
            .ends_with("setup/drive_c/Quest/Quest.exe")
    );
    Ok(())
}

#[test]
fn an_installer_that_leaves_no_game_or_fails_leaves_nothing() -> TestResult {
    for installs in [true, false] {
        let console = Console::new(move |run, _| {
            let setup = run.staging_dir.join("setup");
            write_in(&setup, &[("drive_c/readme.txt", b"no program")])?;
            // As the kernel makes the work directory of a layer, which stays when the
            // installer is ended.
            let locked = run.staging_dir.join("setup.work/work");
            // More folders in each other than a process may open.
            let deep = "d/".repeat(1500);
            fs::create_dir_all(setup.join(&deep))?;
            fs::create_dir_all(&locked)?;
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o000))?;
            Ok(installs)
        })?;
        console.put(&[("setup.exe", &nsis())])?;
        let report = console.import(&Interrupt::new())?;
        assert_eq!(report.end, ImportEnd::Completed);
        let reasons: Vec<_> = report.not_imported.iter().map(|file| file.reason).collect();
        let refused: &[Reason] = if installs {
            &[Reason::NotInstalled]
        } else {
            &[]
        };
        assert_eq!(reasons, refused);
        assert_eq!(console.incoming()?, 0);
        assert_eq!(console.library.games()?, []);
    }
    Ok(())
}

#[test]
fn an_installer_that_needs_the_player_is_held() -> TestResult {
    for (failed, expected) in [
        (InstallerFailed::Asks, Some(Hold::Needs(Need::Answer))),
        (
            InstallerFailed::Failed,
            Some(Hold::Failed(TransferFailure::NotInstalled)),
        ),
        (InstallerFailed::Ended, None),
    ] {
        let console = Console::with_runner(Fails(failed))?;
        console.put(&[("Old Quest-setup.exe", &nsis())])?;
        let mut held = None;
        let games = console.scan()?.games;
        let report = console
            .library
            .import(&games, Place::Console, &Interrupt::new(), |event| {
                if let ImportEvent::Held { candidate, hold } = event {
                    held = Some((candidate.title().to_owned(), hold));
                }
            });
        let refused = usize::from(expected.is_none());
        assert_eq!(held, expected.map(|hold| ("Old Quest".to_owned(), hold)));
        assert_eq!(report.not_imported.len(), refused);
        assert_eq!(report.end, ImportEnd::Completed);
    }
    Ok(())
}

#[test]
fn a_game_whose_installer_the_player_answers_is_installed() -> TestResult {
    let console = Console::with_runner(Fails(InstallerFailed::Asks))?;
    console.put(&[("setup.exe", &nsis())])?;
    let found = console.scan()?.games;
    let candidate = found.first().ok_or("no game")?;
    let answered = InstallsWhileImporting(&console);
    let answer = |runner: &dyn InstallerRunner, interrupt: &Interrupt| {
        console
            .library
            .install_answered(candidate, Place::Console, runner, interrupt)
            .map_err(|end| format!("{end:?}"))
    };
    let closed = Interrupt::new();
    closed.stop();
    assert_eq!(
        answer(&Fails(InstallerFailed::Ended), &closed),
        Err("Interrupted(Stopped)".to_owned())
    );
    assert_eq!(
        answer(&Fails(InstallerFailed::Failed), &Interrupt::new()),
        Err("Closed".to_owned()),
        "the player closed it from its own window"
    );
    let game = answer(&answered, &Interrupt::new())?.ok_or("on the console")?;
    assert_eq!(game.title, "Star Quest");
    assert_eq!(console.library.games()?, [game]);
    assert_eq!(answer(&answered, &Interrupt::new())?, None);
    assert_eq!(console.incoming()?, 0);
    Ok(())
}

#[test]
fn a_game_that_the_player_answers_goes_to_a_drive_that_is_there() -> TestResult {
    let console = Console::with_runner(Fails(InstallerFailed::Asks))?;
    console.put(&[("setup.exe", &nsis())])?;
    let found = console.scan()?.games;
    let candidate = found.first().ok_or("no game")?;
    let drive = tempfile::tempdir()?;
    let id: GamesDriveId = "00112233-4455-6677-8899-aabbccddeeff".parse()?;
    let answer = || {
        console
            .library
            .install_answered(
                candidate,
                Place::Drive(id),
                &InstallsWhileImporting(&console),
                &Interrupt::new(),
            )
            .map_err(|end| format!("{end:?}"))
    };
    assert_eq!(answer(), Err("Interrupted(DriveRemoved)".to_owned()));
    let root = || fs::File::open(drive.path());
    assert!(
        console
            .library
            .add_drive(&id, &root()?, "Fast 1 TB", 1_000)?
    );
    assert!(console.library.connect_drive(&id, drive.path(), root()?)?);
    let game = answer()?.ok_or("on the console")?;
    assert_eq!(game.place, Place::Drive(id));
    let kept = drive.path().join("games").join(game.id.to_string());
    assert!(kept.is_dir());
    assert_eq!(fs::read_dir(drive.path().join("incoming"))?.count(), 0);
    Ok(())
}

#[test]
fn an_installer_answered_while_the_game_of_another_is_kept_leaves_it_whole() -> TestResult {
    let console = Console::with_runner(Fails(InstallerFailed::Asks))?;
    console.put(&[("one.exe", &nsis()), ("two.exe", &nsis())])?;
    let found = console.scan()?.games;
    let [one, two] = found.as_slice() else {
        return Err("not two games".into());
    };
    let runner = InstallsBeforeAnother {
        console: &console,
        other: two,
    };
    let game = console
        .library
        .install_answered(one, Place::Console, &runner, &Interrupt::new())
        .map_err(|end| format!("{end:?}"))?
        .ok_or("on the console")?;
    assert_eq!(game.title, "Star Quest");
    assert_eq!(console.incoming()?, 0);
    Ok(())
}

#[test]
fn an_import_that_is_stopped_ends_the_installer() -> TestResult {
    let interrupt = Arc::new(Interrupt::new());
    let stop = Arc::clone(&interrupt);
    let console = Console::new(move |_, is_stopped| {
        assert!(!is_stopped());
        stop.stop();
        Ok(!is_stopped())
    })?;
    console.put(&[("setup.exe", &nsis())])?;
    let report = console.import(&interrupt)?;
    assert_eq!(report.end, ImportEnd::Interrupted(Interruption::Stopped));
    assert_eq!(report.not_imported, []);
    assert_eq!(console.incoming()?, 0);
    Ok(())
}

#[test]
fn an_import_is_stopped_after_the_installer_ended_too() -> TestResult {
    let interrupt = Arc::new(Interrupt::new());
    let stop = Arc::clone(&interrupt);
    let console = Console::new(move |run, _| {
        stop.stop();
        lay_down(run)
    })?;
    console.put(&[("setup.exe", &nsis())])?;
    // Its digest takes longer than the installer.
    fs::File::options()
        .write(true)
        .open(console.dir.path().join("drive/setup.exe"))?
        .set_len(256 << 20)?;
    let report = console.import(&interrupt)?;
    assert_eq!(report.end, ImportEnd::Interrupted(Interruption::Stopped));
    assert_eq!(console.incoming()?, 0);
    assert_eq!(console.library.games()?, []);
    Ok(())
}

#[test]
fn links_pipes_and_closed_folders_of_an_installer_are_passed_over() -> TestResult {
    let console = Console::new(|run, _| {
        lay_down(run)?;
        let setup = run.staging_dir.join("setup");
        let outside = run.staging_dir.join("outside");
        write_in(
            &outside,
            &[(
                "a.desktop",
                shortcut("A", "Program Files/Star Quest", "quest.exe").as_bytes(),
            )],
        )?;
        let shortcuts = setup.join("drive_c/proton_shortcuts");
        symlink(outside.join("a.desktop"), shortcuts.join("link.desktop"))?;
        symlink("/dev/zero", shortcuts.join("endless.desktop"))?;
        symlink(&outside, setup.join("drive_c/outside"))?;
        rustix::fs::mknodat(
            CWD,
            shortcuts.join("pipe.desktop"),
            FileType::Fifo,
            Mode::RWXU,
            0,
        )?;
        for (name, mode) in [("closed", 0o000), ("listed", 0o600)] {
            let folder = setup.join("drive_c").join(name);
            write_in(&folder, &[("game.exe", &program(300))])?;
            fs::set_permissions(&folder, fs::Permissions::from_mode(mode))?;
        }
        Ok(true)
    })?;
    console.put(&[("setup.exe", &nsis())])?;
    let game = console.install()?;
    assert_eq!(game.title, "Star Quest");
    assert!(console.library.remove(&game.id, |_| {})?);
    assert!(
        !game
            .reachable_files()?
            .content_dir
            .clone()
            .ok_or("one file")?
            .exists()
    );
    Ok(())
}

#[test]
fn folders_are_told_apart_by_their_whole_names() -> TestResult {
    let console = Console::new(|run, _| {
        write_in(
            &run.staging_dir.join("setup"),
            &[
                ("drive_c/windowsgames/Quest 2/quest.exe", &program(900)),
                ("drive_c/windowsgames/Quest/quest.exe", &program(300)),
                (
                    "drive_c/proton_shortcuts/a.desktop",
                    shortcut("Quest", "windowsgames/Quest", "quest.exe").as_bytes(),
                ),
            ],
        )?;
        Ok(true)
    })?;
    console.put(&[("setup.exe", &nsis())])?;
    let game = console.install()?;
    assert!(
        game.reachable_files()?
            .content
            .ends_with("windowsgames/Quest/quest.exe")
    );
    Ok(())
}

#[test]
fn the_progress_is_that_of_the_installer() -> TestResult {
    let console = Console::new(|run, _| lay_down(run))?;
    let mut bytes = nsis();
    bytes.resize(100_000, 0);
    console.put(&[("setup.exe", &bytes)])?;
    let mut told = Vec::new();
    console.library.import(
        &console.scan()?.games,
        Place::Console,
        &Interrupt::new(),
        |event| {
            if let ImportEvent::Progress { copied, total, .. } = event {
                told.push((copied, total));
            }
        },
    );
    assert_eq!(told, [(50_000, 100_000), (100_000, 100_000)]);
    Ok(())
}

#[test]
fn only_what_installs_a_game_is_offered() -> TestResult {
    let runs = Arc::new(AtomicU32::new(0));
    let counted = Arc::clone(&runs);
    let console = Console::new(move |_, _| {
        counted.fetch_add(1, Ordering::Relaxed);
        Ok(false)
    })?;
    console.put(&[
        ("unins000.exe", &inno_setup()),
        ("vcredist_x64.exe", &nsis()),
        ("Loose.exe", &program(300)),
        ("text.msi", b"not a package"),
        ("Quest/Quest.exe", &program(300)),
        ("Quest/redist/setup.exe", &nsis()),
        // Neither a game's folder nor a helper, whatever its name.
        ("Downloads/openttd-16.0-windows-win64.exe", &nsis()),
    ])?;
    let found = console.scan()?;
    let titles: Vec<_> = found.games.iter().map(|game| game.title()).collect();
    assert_eq!(titles, ["openttd", "Quest"]);
    assert_eq!(found.refused, []);
    assert_eq!(runs.load(Ordering::Relaxed), 0);
    Ok(())
}
