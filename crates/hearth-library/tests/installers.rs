//! Installers of Windows games: finding them, running them, and what they leave.

use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use hearth_games::{GameId, InstallerKind, SystemId};
use hearth_library::{
    DISC_READER, DriveContents, Game, ImportEnd, ImportEvent, ImportReport, InstallerFailed,
    InstallerRun, InstallerRunner, Interrupt, Interruption, Library, Place, Reason,
};
use rustix::fs::{CWD, FileType, Mode};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

mod program;

use program::program;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const SYSTEMS: &[SystemId] = &[SystemId::Gba, SystemId::Pc];

/// The first bytes of a package of Windows Installer.
const PACKAGE: &[u8] = &[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1, 0, 0];

/// A program whose manifest names `tool`, which made it, as small as Windows allows.
fn made_with(tool: &str) -> Vec<u8> {
    const OPTIONAL: usize = 0x58;
    const SECTION: usize = OPTIONAL + 0xe0;
    const RESOURCES: usize = 0x200;
    const ADDRESS: u32 = 0x1000;
    const MANIFEST: usize = 0x58;
    let manifest = format!(r#"<assembly><assemblyIdentity name="{tool}"/></assembly>"#);
    let size = u32::try_from(MANIFEST + manifest.len()).unwrap_or(0);
    let mut bytes = program(RESOURCES);
    let mut put = |at: usize, values: &[u32]| {
        for (index, value) in values.iter().enumerate() {
            let at = at + 4 * index;
            bytes.resize(bytes.len().max(at + 4), 0);
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
    };
    let resources = u32::try_from(RESOURCES).unwrap_or(0);
    put(0x44, &[0x0001_014c]);
    put(0x54, &[0xe0]);
    put(OPTIONAL, &[0x10b]);
    put(OPTIONAL + 112, &[ADDRESS, size]);
    put(SECTION + 8, &[size, ADDRESS, size, resources]);
    // Each directory has one entry, of an id: the manifests, their names, their languages.
    let directory = 1 << 31;
    put(RESOURCES + 0x0c, &[1 << 16, 24, directory | 0x18]);
    put(RESOURCES + 0x18 + 0x0c, &[1 << 16, 1, directory | 0x30]);
    put(RESOURCES + 0x30 + 0x0c, &[1 << 16, 1033, 0x48]);
    let length = u32::try_from(manifest.len()).unwrap_or(0);
    put(RESOURCES + 0x48, &[ADDRESS + 0x58, length, 0, 0]);
    bytes.extend_from_slice(manifest.as_bytes());
    bytes
}

fn inno_setup() -> Vec<u8> {
    made_with("JR.Inno.Setup")
}

fn nsis() -> Vec<u8> {
    made_with("Nullsoft.NSIS.exehead")
}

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
            _ => Err(InstallerFailed),
        }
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
        let dir = tempfile::tempdir()?;
        for name in ["drive", "hearth", "catalog"] {
            fs::create_dir(dir.path().join(name))?;
        }
        let library = Library::open(
            &dir.path().join("hearth"),
            &dir.path().join("catalog"),
            Path::new(DISC_READER),
        )?
        .with_installers(Runner(Box::new(run)));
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

fn write_in(dir: &Path, files: &[(&str, &[u8])]) -> TestResult {
    for (path, bytes) in files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().ok_or("no parent")?)?;
        fs::write(path, bytes)?;
    }
    Ok(())
}

/// A shortcut to `program` in `folder`, as Proton notes it.
fn shortcut(name: &str, folder: &str, program: &str) -> String {
    format!(
        "[Desktop Entry]\nName={name}\nType=Application\n\
         Path=/tmp/hearth-pc/pfx/drive_c/{folder}\nStartupWMClass={program}\n"
    )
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
fn an_installer_that_leaves_no_game_or_fails_is_refused_and_leaves_nothing() -> TestResult {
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
        assert_eq!(report.not_imported.len(), 1);
        assert_eq!(report.not_imported[0].reason, Reason::NotInstalled);
        assert_eq!(console.incoming()?, 0);
        assert_eq!(console.library.games()?, []);
    }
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

#[test]
fn an_installer_is_known_by_the_id_of_the_game_it_installs() -> TestResult {
    let console = Console::new(|run, _| lay_down(run))?;
    console.put(&[
        ("setup_quest.exe", &inno_setup()),
        ("setup_quest-1.bin", b"its data"),
        ("setup_other-1.bin", b"another game's"),
    ])?;
    let found = console.scan()?;
    let [installer] = &found.games[..] else {
        return Err(format!("{found:?}").into());
    };
    let names: Vec<_> = installer
        .sources()
        .into_iter()
        .filter_map(Path::file_name)
        .collect();
    assert_eq!(names, ["setup_quest.exe", "setup_quest-1.bin"]);
    let id = installer
        .id(|file| file.digest(&Interrupt::new()))
        .map_err(|reason| format!("{reason:?}"))?;
    assert_eq!(console.install()?.id, id);
    Ok(())
}
