//! Patches, extensions and newer versions of Windows games: which game each goes into, what
//! the game then is, and the way back.

use std::collections::HashSet;
use std::fs::{self, File};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use hearth_games::{GameId, SystemId};
use hearth_library::{
    Candidate, DISC_READER, Game, GameFiles, Hold, ImportEvent, ImportReport, InstallerFailed,
    InstallerRun, InstallerRunner, Interrupt, Library, Need, Place, Reason, Unchanged, arrange,
};
use rustix::fs::{CWD, FileType, Mode, mknodat};
use tempfile::TempDir;

mod installer;
mod program;

use installer::{inno_setup, nsis, shortcut, write_in};
use program::program;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const QUEST: &str = "drive_c/Games/Quest";

/// The drive for games of a [`Console::with_games_drive`].
const GAMES_DRIVE: &str = "0c2ff6b7-4b1c-4e1a-9d2e-1f0a5c3b7d90";

/// What the installers of the drive do, each by its name.
struct Installers;

impl Installers {
    fn install(run: &InstallerRun<'_>) -> TestResult<Result<(), InstallerFailed>> {
        let name = run.installer.file_stem().unwrap_or_default();
        let setup = run.staging_dir.join("setup");
        fs::create_dir(&setup)?;
        let put = |files: &[(&str, &[u8])]| {
            let files: Vec<_> = files
                .iter()
                .map(|(path, bytes)| (format!("{QUEST}/{path}"), *bytes))
                .collect();
            let files: Vec<_> = files
                .iter()
                .map(|(path, bytes)| (&**path, *bytes))
                .collect();
            write_in(&setup, &files)
        };
        let register = |version: &str| {
            let programs = format!(
                "[[programs]]\nname = \"Quest {version}\"\nversion = \"{version}\"\n\
                 folder = \"{QUEST}\"\n"
            );
            fs::write(run.staging_dir.join("programs.toml"), programs)
        };
        let link = |folder: &str, program: &str| {
            let text = shortcut("Quest", folder, program);
            write_in(
                &setup,
                &[("drive_c/proton_shortcuts/new.desktop", text.as_bytes())],
            )
        };
        let name = name.to_string_lossy();
        if run.content_dir.is_none() && !name.starts_with("setup") {
            return Ok(match &*name {
                "tool" => Ok(()),
                _ => Err(InstallerFailed::Failed),
            });
        }
        match &*name {
            "setup_quest_1.0" | "setup_quest_1.1" => {
                let version = &name["setup_quest_".len()..];
                put(&[
                    ("bin/quest.exe", &program(300)),
                    ("version", version.as_bytes()),
                    ("same", b"same"),
                    ("old", b"old"),
                ])?;
                link("Games/Quest/bin", "quest.exe")?;
                register(version)?;
            }
            "quest_patch_2" | "quest_patch_10" => {
                put(&[("version", name.as_bytes()), (&name, b"")])?;
                let old = setup.join(QUEST).join("old");
                mknodat(CWD, old, FileType::CharacterDevice, Mode::empty(), 0)?;
                register(&name["quest_patch_".len()..])?;
            }
            "quest_dlc_island" => {
                put(&[("island.exe", &program(200)), ("version", b"island")])?;
            }
            "quest_dlc_program" => {
                put(&[("expansion.exe", &program(900))])?;
                link("Games/Quest", "expansion.exe")?;
            }
            "quest_patch_elsewhere" => {
                put(&[("version", b"elsewhere")])?;
                write_in(&setup, &[("drive_c/Other/other.exe", &program(300))])?;
                link("Other", "other.exe")?;
            }
            "quest_patch_nothing" | "tool" => {
                write_in(&setup, &[("drive_c/Games/readme", b"read me")])?;
            }
            "quest_patch_asks" => return Ok(Err(InstallerFailed::Asks)),
            _ => return Ok(Err(InstallerFailed::Failed)),
        }
        Ok(Ok(()))
    }
}

impl InstallerRunner for Installers {
    fn run(
        &self,
        run: InstallerRun<'_>,
        _: &mut dyn FnMut(u32),
        _: &dyn Fn() -> bool,
    ) -> Result<(), InstallerFailed> {
        Self::install(&run).unwrap_or(Err(InstallerFailed::Ended))
    }
}

struct Console {
    dir: TempDir,
    library: Library,
    /// Where new games go.
    place: Place,
}

impl Console {
    fn new() -> TestResult<Self> {
        let dir = tempfile::tempdir()?;
        for name in ["drive", "hearth", "catalog"] {
            fs::create_dir(dir.path().join(name))?;
        }
        let library = Self::open(dir.path())?;
        let place = Place::Console;
        Ok(Self {
            dir,
            library,
            place,
        })
    }

    /// A console whose new games go to a drive for games.
    fn with_games_drive() -> TestResult<Self> {
        let mut console = Self::new()?;
        let path = console.dir.path().join("games");
        fs::create_dir(&path)?;
        let id = GAMES_DRIVE.parse()?;
        let root = File::open(path)?;
        assert!(console.library.add_drive(&id, &root, "Fast 1 TB", 1_000)?);
        console.place = Place::Drive(id);
        console.connect_games_drive()?;
        Ok(console)
    }

    fn connect_games_drive(&self) -> TestResult {
        let path = self.dir.path().join("games");
        let (id, root) = (GAMES_DRIVE.parse()?, File::open(&path)?);
        assert!(self.library.connect_drive(&id, &path, root)?);
        Ok(())
    }

    fn open(dir: &Path) -> TestResult<Library> {
        let library = Library::open(
            &dir.join("hearth"),
            &dir.join("catalog"),
            Path::new(DISC_READER),
        )?;
        Ok(library.with_installers(Installers))
    }

    fn restart(self) -> TestResult<Self> {
        self.restart_after("")
    }

    /// Runs `sql` on the database while the console is off.
    fn restart_after(self, sql: &str) -> TestResult<Self> {
        let Self {
            dir,
            library,
            place,
        } = self;
        drop(library);
        let database = dir.path().join("hearth/library/library.sqlite");
        rusqlite::Connection::open(database)?.execute_batch(sql)?;
        let library = Self::open(dir.path())?;
        Ok(Self {
            dir,
            library,
            place,
        })
    }

    /// Has the drive hold these files alone.
    fn put(&self, files: &[(&str, &[u8])]) -> TestResult {
        let drive = self.dir.path().join("drive");
        fs::remove_dir_all(&drive)?;
        fs::create_dir(&drive)?;
        write_in(&drive, files)
    }

    /// Has the drive hold these installers alone.
    fn put_installers(&self, names: &[&str]) -> TestResult {
        let files: Vec<_> = names
            .iter()
            .map(|name| {
                (
                    format!("{name}.exe"),
                    [nsis(), name.as_bytes().to_vec()].concat(),
                )
            })
            .collect();
        let files: Vec<_> = files
            .iter()
            .map(|(name, bytes)| (&**name, &**bytes))
            .collect();
        self.put(&files)
    }

    fn scan(&self) -> TestResult<Vec<Candidate>> {
        let drive = self.dir.path().join("drive");
        let found = self
            .library
            .scan(&[drive], &[SystemId::Pc], &Interrupt::new(), |_| {})?;
        Ok(found.ok_or("scan interrupted")?.games)
    }

    fn import_these(&self, games: &[Candidate]) -> ImportReport {
        let mut order: Vec<_> = (0..games.len()).collect();
        arrange(games, &mut order);
        let games: Vec<_> = order.into_iter().map(|game| games[game].clone()).collect();
        self.library
            .import(&games, self.place, &Interrupt::new(), |_| {})
    }

    fn import(&self) -> TestResult<ImportReport> {
        Ok(self.import_these(&self.scan()?))
    }

    /// Imports what these installers bring.
    fn install(&self, names: &[&str]) -> TestResult<ImportReport> {
        self.put_installers(names)?;
        self.import()
    }

    /// The one game of the console.
    fn game(&self) -> TestResult<Game> {
        let mut games = self.library.games()?;
        let game = games.pop().ok_or("no game")?;
        assert_eq!(games, [], "more than one game");
        Ok(game)
    }

    /// The text of a file in the folder of Quest.
    fn text(&self, name: &str) -> TestResult<String> {
        let setup = files(&self.game()?)?.content_dir.ok_or("no directory")?;
        Ok(fs::read_to_string(setup.join(QUEST).join(name))?)
    }

    fn game_dir(&self, id: &GameId) -> PathBuf {
        let games = self.dir.path().join("hearth/library/games");
        games.join(id.to_string())
    }

    /// The names of what was added to the game, with its version.
    fn additions(&self) -> TestResult<(Option<String>, Vec<String>)> {
        let additions = self.library.additions(&self.game()?.id)?;
        let names = additions.added.into_iter().map(|added| added.name);
        Ok((additions.version, names.collect()))
    }

    fn is_tidy(&self) -> TestResult<bool> {
        let incoming = self.dir.path().join("hearth/library/incoming");
        Ok(fs::read_dir(incoming)?.next().is_none())
    }
}

fn files(game: &Game) -> TestResult<GameFiles> {
    Ok(game.reachable_files()?.clone())
}

fn refusals(report: &ImportReport) -> Vec<(&str, Reason, Option<&str>)> {
    let refusals = report.not_imported.iter();
    refusals
        .map(|refusal| (&*refusal.file.file, refusal.reason, refusal.game.as_deref()))
        .collect()
}

#[test]
fn a_patch_goes_into_its_game_which_stays_the_same_one() -> TestResult {
    let console = Console::new()?;
    console.install(&["setup_quest_1.0"])?;
    let before = console.game()?;
    let profile = console.library.create_profile("red")?.id;
    console.library.set_favourite(&profile, &before.id, true)?;

    console.put_installers(&["quest_patch_2"])?;
    let found = console.scan()?;
    assert_eq!(found[0].goes_into(), Some(&before.id));
    let mut events = Vec::new();
    let report =
        console.library.import(
            &found,
            Place::Console,
            &Interrupt::new(),
            |event| match event {
                ImportEvent::Updating(id) => events.push(("updating", id)),
                ImportEvent::Updated(game) => events.push(("updated", game.id)),
                _ => {}
            },
        );

    assert_eq!(report.updated, [before.id]);
    assert_eq!(report.imported, []);
    assert_eq!(events, [("updating", before.id), ("updated", before.id)]);
    let game = console.game()?;
    assert_eq!((game.id, &game.title), (before.id, &before.title));
    assert_eq!((game.added, &game.files), (before.added, &before.files));
    assert_eq!(console.text("version")?, "quest_patch_2");
    assert_eq!(console.text("same")?, "same");
    let old = console
        .game_dir(&game.id)
        .join("setup")
        .join(QUEST)
        .join("old");
    assert_eq!(fs::symlink_metadata(old)?.rdev(), 0);
    assert_eq!(
        console.additions()?,
        (Some("2".into()), vec!["quest patch 2".into()])
    );
    let history = console.library.history(&profile)?;
    assert!(history.get(&game.id).is_some_and(|play| play.favourite));
    assert!(console.scan()?[0].already_on_console());
    assert!(console.is_tidy()?);
    Ok(())
}

#[test]
fn going_back_brings_the_game_before_the_import() -> TestResult {
    let console = Console::new()?;
    console.install(&["setup_quest_1.0"])?;
    let before = console.game()?;
    let report = console.install(&["quest_dlc_island", "quest_patch_10", "quest_patch_2"])?;
    assert_eq!(report.updated, [before.id]);
    assert_eq!(
        console.additions()?.1,
        ["quest patch 2", "quest patch 10", "quest dlc island"]
    );
    assert_eq!(console.text("version")?, "island");
    let previous = console.library.additions(&before.id)?.previous;
    let previous = previous.ok_or("no previous version")?;
    assert_eq!(previous.version.as_deref(), Some("1.0"));
    // The texts "1.0" and "old", which only that version has.
    assert_eq!(previous.size, 6);

    let console = console.restart()?;
    let game = console.library.go_back(&before.id)?;
    assert_eq!(game, before);
    assert_eq!(console.game()?, before);
    assert_eq!(console.text("version")?, "1.0");
    assert_eq!(console.text("old")?, "old");
    assert_eq!(console.additions()?, (Some("1.0".into()), Vec::new()));
    assert!(matches!(
        console.library.go_back(&before.id),
        Err(Unchanged::NoPrevious)
    ));
    // What was undone can be added again.
    assert!(!console.scan()?.iter().any(Candidate::already_on_console));
    assert_eq!(console.import()?.updated, [before.id]);
    assert!(console.is_tidy()?);
    Ok(())
}

#[test]
fn the_previous_version_goes_alone() -> TestResult {
    let console = Console::new()?;
    console.install(&["setup_quest_1.0"])?;
    let id = console.game()?.id;
    assert!(!console.library.delete_previous(&id)?);
    console.install(&["quest_patch_2"])?;
    assert!(console.library.delete_previous(&id)?);
    assert_eq!(console.library.additions(&id)?.previous, None);
    assert_eq!(console.text("same")?, "same");
    let same = console.game_dir(&id).join("setup").join(QUEST).join("same");
    assert_eq!(fs::metadata(same)?.nlink(), 1);
    assert!(console.is_tidy()?);
    Ok(())
}

#[test]
fn a_whole_newer_version_goes_over_the_older_one_even_in_the_same_import() -> TestResult {
    let console = Console::new()?;
    let report = console.install(&["setup_quest_1.1", "setup_quest_1.0", "quest_dlc_island"])?;
    let game = console.game()?;
    assert_eq!(report.imported, [game.id]);
    assert_eq!(report.updated, [game.id]);
    assert_eq!(console.additions()?.1, ["quest", "quest dlc island"]);
    assert_eq!(console.additions()?.0.as_deref(), Some("1.1"));
    Ok(())
}

#[test]
fn what_does_not_go_with_a_game_leaves_it_as_it_was() -> TestResult {
    let console = Console::new()?;
    console.install(&["setup_quest_1.0"])?;
    let before = console.game()?;
    for name in [
        "quest_patch_nothing",
        "quest_patch_elsewhere",
        "quest_patch_fails",
    ] {
        let report = console.install(&[name])?;
        let file = format!("{name}.exe");
        assert_eq!(
            refusals(&report),
            [(&*file, Reason::DoesNotGoWith, Some("Quest"))]
        );
        assert_eq!(console.game()?, before);
        assert_eq!(console.text("version")?, "1.0");
        assert_eq!(console.library.additions(&before.id)?.previous, None);
        assert!(console.is_tidy()?);
    }
    Ok(())
}

#[test]
fn after_one_that_fails_the_others_are_not_tried() -> TestResult {
    let console = Console::new()?;
    console.install(&["setup_quest_1.0"])?;
    let report = console.install(&["quest_patch_2", "quest_patch_3", "quest_patch_10"])?;
    assert_eq!(
        refusals(&report),
        [
            ("quest_patch_3.exe", Reason::DoesNotGoWith, Some("Quest")),
            ("quest_patch_10.exe", Reason::AfterAnother, Some("Quest")),
        ]
    );
    assert_eq!(console.text("version")?, "quest_patch_2");
    Ok(())
}

#[test]
fn an_extension_with_a_program_of_its_own_starts_with_it() -> TestResult {
    let console = Console::new()?;
    console.install(&["setup_quest_1.0"])?;
    let before = console.game()?;
    console.install(&["quest_dlc_program"])?;
    assert!(files(&console.game()?)?.content.ends_with("expansion.exe"));
    assert_eq!(console.library.go_back(&before.id)?, before);
    Ok(())
}

#[test]
fn a_patch_that_asks_is_held() -> TestResult {
    let console = Console::new()?;
    console.install(&["setup_quest_1.0"])?;
    console.put_installers(&["quest_patch_asks"])?;
    let mut held = Vec::new();
    let found = console.scan()?;
    console
        .library
        .import(&found, Place::Console, &Interrupt::new(), |event| {
            if let ImportEvent::Held { hold, .. } = event {
                held.push(hold);
            }
        });
    assert_eq!(held, [Hold::Needs(Need::Answer)]);
    Ok(())
}

#[test]
fn the_player_answers_a_patch_too() -> TestResult {
    let console = Console::new()?;
    console.install(&["setup_quest_1.0"])?;
    console.put_installers(&["quest_patch_2"])?;
    let found = console.scan()?;
    let answered =
        console
            .library
            .install_answered(&found[0], Place::Console, &Installers, &Interrupt::new());
    assert_eq!(answered.ok().flatten(), Some(console.game()?));
    assert_eq!(console.text("version")?, "quest_patch_2");
    Ok(())
}

#[test]
fn the_player_corrects_which_game_it_is_for() -> TestResult {
    let console = Console::new()?;
    console.install(&["setup_quest_1.0"])?;
    let id = console.game()?.id;

    // Nothing in its name says that it is for one.
    let report = console.install(&["tool"])?;
    assert_eq!(
        refusals(&report),
        [("tool.exe", Reason::NotInstalled, None)]
    );

    console.put_installers(&["quest_dlc_island"])?;
    let mut found = console.scan()?;
    let games = console.library.games()?;
    assert_eq!(games.len(), 1);
    assert!(found[0].may_go_into(&games[0]));
    found[0].send_to(None);
    let report = console.import_these(&found);
    assert_eq!(
        refusals(&report),
        [("quest_dlc_island.exe", Reason::ForWhichGame, None)]
    );
    found[0].send_to(Some(id));
    assert_eq!(console.import_these(&found).updated, [id]);
    Ok(())
}

#[test]
fn an_open_game_is_not_changed() -> TestResult {
    let console = Console::new()?;
    console.install(&["setup_quest_1.0"])?;
    let id = console.game()?.id;
    console.library.set_open_games(None);
    let report = console.install(&["quest_patch_2"])?;
    assert_eq!(
        refusals(&report),
        [("quest_patch_2.exe", Reason::GameOpen, Some("Quest"))]
    );
    console.library.set_open_games(Some(HashSet::new()));
    console.import()?;
    console.library.set_open_games(Some(HashSet::from([id])));
    assert!(matches!(console.library.go_back(&id), Err(Unchanged::Open)));
    assert_eq!(console.text("version")?, "quest_patch_2");
    Ok(())
}

#[test]
fn a_change_cut_short_after_the_move_is_completed() -> TestResult {
    let console = Console::new()?;
    console.install(&["setup_quest_1.0"])?;
    let id = console.game()?.id;
    console.install(&["quest_dlc_program"])?;
    let changed = console.game()?;
    // As if the record had not followed the files.
    let console = console
        .restart_after("UPDATE games SET entry = 'drive_c/Games/Quest/gone.exe', size = 1")?;
    assert_eq!(console.game()?, changed);
    assert_eq!(changed.id, id);
    Ok(())
}

#[test]
fn a_state_of_a_newer_hearth_is_left_alone() -> TestResult {
    let console = Console::new()?;
    console.install(&["setup_quest_1.0"])?;
    let game = console.game()?;
    let state = console.game_dir(&game.id).join("additions.toml");
    fs::write(state, "format = 2\n")?;
    let console = console.restart()?;
    assert_eq!(console.game()?, game);
    assert!(matches!(
        console.library.additions(&game.id),
        Err(Unchanged::NeedsNewerHearth)
    ));
    console.put_installers(&["quest_patch_2"])?;
    let mut found = console.scan()?;
    assert_eq!(found[0].goes_into(), None);
    found[0].send_to(Some(game.id));
    let report = console.import_these(&found);
    assert_eq!(report.not_imported[0].reason, Reason::NeedsNewerHearth);
    Ok(())
}

#[test]
fn a_newer_version_of_a_removed_game_finds_its_saves() -> TestResult {
    let console = Console::new()?;
    console.install(&["setup_quest_1.0"])?;
    let id = console.game()?.id;
    console.install(&["setup_quest_1.1"])?;
    assert!(console.library.remove(&id, |_| {})?);

    let report = console.import()?;
    assert_eq!(report.imported, [id]);
    assert_eq!(
        console.additions()?,
        (Some("1.1".into()), vec!["quest".into()])
    );
    assert!(console.scan()?[0].already_on_console());
    // The first version is then another one of the game.
    console.put_installers(&["setup_quest_1.0"])?;
    assert_eq!(console.scan()?[0].goes_into(), Some(&id));
    Ok(())
}

#[test]
fn what_was_undone_or_refused_is_a_game_of_its_own_again() -> TestResult {
    let console = Console::new()?;
    console.put(&borrowed(&folder("1.0")))?;
    console.import()?;
    let quest = console.game()?.id;
    console.put(&borrowed(&folder("1.1")))?;
    console.library.set_open_games(Some(HashSet::from([quest])));
    assert_eq!(console.import()?.not_imported[0].reason, Reason::GameOpen);
    console.library.set_open_games(Some(HashSet::new()));
    console.import()?;
    console.library.go_back(&quest)?;
    assert!(console.library.remove(&quest, |_| {})?);

    let newer = console.import()?.imported;
    assert_ne!(newer, [quest]);
    // It stays that game, even once it changed the other one.
    assert!(console.library.remove(&newer[0], |_| {})?);
    console.put(&borrowed(&folder("1.0")))?;
    assert_eq!(console.import()?.imported, [quest]);
    console.put(&borrowed(&folder("1.1")))?;
    assert_eq!(console.import()?.updated, [quest]);
    assert!(console.library.remove(&quest, |_| {})?);
    assert_eq!(console.import()?.imported, newer);
    Ok(())
}

/// A game brought as a folder, at `version`.
fn folder(version: &'static str) -> Vec<(String, Vec<u8>)> {
    let name = |file: &str| format!("Quest v{version}/{file}");
    vec![
        (name("quest.exe"), program(300)),
        (name("data/big"), vec![7; 3 << 20]),
        (
            name("data/tail"),
            [vec![7; 2 << 20], version.into()].concat(),
        ),
        (name(version), Vec::new()),
    ]
}

fn borrowed(files: &[(String, Vec<u8>)]) -> Vec<(&str, &[u8])> {
    files
        .iter()
        .map(|(name, bytes)| (&**name, &**bytes))
        .collect()
}

#[test]
fn a_newer_folder_takes_the_place_of_the_older_one() -> TestResult {
    let console = Console::new()?;
    console.put(&borrowed(&folder("1.0")))?;
    console.import()?;
    let before = console.game()?;
    let files = files(&before)?.content_dir.ok_or("no directory")?;
    let inode = |name: &str| fs::metadata(files.join(name)).map(|file| file.ino());
    let big = inode("data/big")?;
    let tail = inode("data/tail")?;

    console.put(&borrowed(&folder("1.1")))?;
    assert_eq!(console.import()?.updated, [before.id]);
    let game = console.game()?;
    assert_eq!((game.id, &game.title), (before.id, &before.title));
    assert!(files.join("1.1").exists() && !files.join("1.0").exists());
    // The same file is there once, one that ends otherwise is new.
    assert_eq!(inode("data/big")?, big);
    assert_ne!(inode("data/tail")?, tail);
    let expected = folder("1.1");
    assert_eq!(fs::read(files.join("data/tail"))?, expected[2].1);
    let previous = console.library.additions(&game.id)?.previous;
    assert_eq!(previous.map(|it| it.size), Some((2 << 20) + 3));

    // Neither the version there nor the one it replaced is offered again.
    assert!(console.scan()?[0].already_on_console());
    console.put(&borrowed(&folder("1.0")))?;
    assert!(console.scan()?[0].already_on_console());

    assert_eq!(console.library.go_back(&game.id)?, before);
    assert!(files.join("1.0").exists() && !files.join("1.1").exists());
    assert!(console.is_tidy()?);
    Ok(())
}

#[test]
fn a_folder_and_an_installer_never_go_together() -> TestResult {
    let console = Console::new()?;
    console.install(&["setup_quest_1.0"])?;
    console.put(&borrowed(&folder("1.1")))?;
    let found = console.scan()?;
    assert_eq!(found[0].goes_into(), None);
    assert!(!found[0].may_go_into(&console.library.games()?[0]));
    Ok(())
}

#[test]
fn a_folder_with_another_program_is_another_game() -> TestResult {
    let console = Console::new()?;
    console.put(&borrowed(&folder("1.0")))?;
    console.import()?;
    let id = console.game()?.id;
    console.put(&[("Quest v1.1/other.exe", &program(400))])?;
    let mut found = console.scan()?;
    assert_eq!(found[0].goes_into(), None);
    // The player knows better.
    found[0].send_to(Some(id));
    assert_eq!(console.import_these(&found).updated, [id]);
    assert!(files(&console.game()?)?.content.ends_with("other.exe"));
    Ok(())
}

#[test]
fn an_installer_of_another_tool_is_matched_by_its_name_too() -> TestResult {
    let console = Console::new()?;
    console.install(&["setup_quest_1.0"])?;
    console.put(&[("Quest Update 3.exe", &inno_setup())])?;
    assert!(console.scan()?[0].goes_into().is_some());
    console.put(&[("Quest 2 Update.exe", &inno_setup())])?;
    assert!(console.scan()?[0].goes_into().is_none());
    Ok(())
}

#[test]
fn a_game_on_a_drive_is_changed_there() -> TestResult {
    let mut console = Console::with_games_drive()?;
    console.put(&borrowed(&folder("1.0")))?;
    console.import()?;
    let before = console.game()?;
    let there = files(&before)?.content_dir.ok_or("no directory")?;
    assert!(there.starts_with(console.dir.path().join("games")));
    let big = fs::metadata(there.join("data/big"))?.ino();

    // New games go elsewhere since.
    console.place = Place::Console;
    console.put(&borrowed(&folder("1.1")))?;
    assert_eq!(console.import()?.updated, [before.id]);
    let game = console.game()?;
    assert_eq!((game.place, &game.files), (before.place, &before.files));
    assert_eq!(fs::metadata(there.join("data/big"))?.ino(), big);
    assert!(there.join("1.1").exists());
    assert_eq!(console.library.go_back(&game.id)?, before);
    assert!(there.join("1.0").exists());

    console.import()?;
    assert!(console.library.delete_previous(&game.id)?);
    assert_eq!(console.library.additions(&game.id)?.previous, None);
    let incoming = console.dir.path().join("games/incoming");
    assert_eq!(fs::read_dir(incoming)?.count(), 0);
    assert!(console.is_tidy()?);
    Ok(())
}

#[test]
fn a_game_whose_drive_is_away_stops_only_what_goes_into_it() -> TestResult {
    let mut console = Console::with_games_drive()?;
    console.install(&["setup_quest_1.0"])?;
    let quest = console.game()?;
    console.place = Place::Console;
    console.put(&[
        ("quest_patch_2.exe", &nsis()),
        ("Other/other.exe", &program(300)),
    ])?;
    let found = console.scan()?;
    assert!(found.iter().any(|game| game.goes_into() == Some(&quest.id)));

    console.library.disconnect_drive(&GAMES_DRIVE.parse()?);
    let away = console.game()?;
    assert_eq!(console.library.additions(&quest.id)?.added, []);
    let report = console.import_these(&found);
    assert_eq!(
        refusals(&report),
        [("quest_patch_2.exe", Reason::NotCopied, Some("Quest"))]
    );
    assert_eq!(report.imported.len(), 1);
    assert_eq!(console.library.game(&quest.id)?, Some(away));

    console.connect_games_drive()?;
    assert_eq!(console.library.game(&quest.id)?, Some(quest));
    Ok(())
}

#[test]
fn a_change_cut_short_on_a_drive_is_completed_once_it_is_back() -> TestResult {
    let console = Console::with_games_drive()?;
    console.install(&["setup_quest_1.0"])?;
    console.install(&["quest_dlc_program"])?;
    let changed = console.game()?;
    let console = console
        .restart_after("UPDATE games SET entry = 'drive_c/Games/Quest/gone.exe', size = 1")?;
    console.connect_games_drive()?;
    assert_eq!(console.game()?, changed);
    Ok(())
}
