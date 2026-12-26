//! Games on a drive that Hearth prepared, across what connects and disconnects it and changes
//! cut short.

use std::fs::{self, File};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use hearth_games::{GameId, ProfileId, SystemId};
use hearth_library::{
    DISC_READER, Error, Game, GamesDrive, GamesDriveId, ImportEnd, ImportReport, Interrupt,
    Interruption, Library, Place, Reason,
};
use rusqlite::Connection;
use tempfile::TempDir;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const SYSTEMS: &[SystemId] = &[SystemId::Gba, SystemId::Ps1];
const DRIVE: &str = "0c2ff6b7-4b1c-4e1a-9d2e-1f0a5c3b7d90";
const OTHER: &str = "a5b0c1d2-0000-4000-8000-0123456789ab";

/// The headers of a 64 by 64 PNG image, all the library reads of a cover.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x40\0\0\0\x40\x08\x06\0\0\0\0\0\0\0\
\0\0\0\0IDAT\0\0\0\0";

struct Console {
    dir: TempDir,
    library: Library,
    player: ProfileId,
}

impl Console {
    /// A console with a drive prepared for games, connected.
    fn new() -> TestResult<Self> {
        let dir = tempfile::tempdir()?;
        for name in ["usb", "catalog", "drive", "other"] {
            fs::create_dir(dir.path().join(name))?;
        }
        let library = open(dir.path())?;
        let drive = dir.path().join("drive");
        assert!(library.add_drive(&DRIVE.parse()?, &File::open(&drive)?, "Fast 1 TB", 1_000)?);
        assert!(library.connect_drive(&DRIVE.parse()?, &drive, File::open(&drive)?)?);
        let player = library.create_profile("cat")?.id;
        Ok(Self {
            dir,
            library,
            player,
        })
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.dir.path().join(relative)
    }

    fn drive(&self) -> TestResult<Place> {
        Ok(Place::Drive(DRIVE.parse()?))
    }

    fn connect(&self) -> TestResult<bool> {
        self.connect_at("drive")
    }

    fn connect_at(&self, relative: &str) -> TestResult<bool> {
        let path = self.path(relative);
        let root = File::open(&path)?;
        Ok(self.library.connect_drive(&DRIVE.parse()?, &path, root)?)
    }

    fn disconnect(&self) -> TestResult {
        self.library.disconnect_drive(&DRIVE.parse()?);
        Ok(())
    }

    fn import(&self, place: Place) -> TestResult<ImportReport> {
        let interrupt = Interrupt::new();
        let found = self
            .library
            .scan(&[self.path("usb")], SYSTEMS, &interrupt, |_| {})?
            .ok_or("scan interrupted")?;
        Ok(self.library.import(&found.games, place, &interrupt, |_| {}))
    }

    /// Imports to `place` a game whose file holds `content`, with its cover.
    fn game_at(&self, place: Place, content: &str) -> TestResult<Game> {
        fs::write(self.path(&format!("usb/{content}.gba")), content)?;
        fs::write(self.path(&format!("usb/{content}.png")), PNG)?;
        self.import(place)?;
        self.game(content)
    }

    fn game(&self, content: &str) -> TestResult<Game> {
        Ok(self.library.game(&id_of(content))?.ok_or("no such game")?)
    }

    /// The directories of the games at `root`.
    fn dirs(&self, root: &str) -> TestResult<Vec<GameId>> {
        let mut games = Vec::new();
        for entry in fs::read_dir(self.path(root).join("games"))? {
            let name = entry?.file_name();
            games.push(name.to_str().ok_or("a name")?.parse()?);
        }
        Ok(games)
    }

    /// Closes the library, runs `sql` on its database and opens it again, without a drive.
    fn reopen_after(self, sql: &str) -> TestResult<Self> {
        let Self {
            dir,
            library,
            player,
        } = self;
        drop(library);
        Connection::open(dir.path().join("hearth/library/library.sqlite"))?.execute_batch(sql)?;
        let library = open(dir.path())?;
        Ok(Self {
            dir,
            library,
            player,
        })
    }
}

fn open(dir: &Path) -> Result<Library, Error> {
    Library::open(
        &dir.join("hearth"),
        &dir.join("catalog"),
        Path::new(DISC_READER),
    )
}

fn id_of(content: &str) -> GameId {
    GameId::of_files(vec![
        sha2::Digest::finalize(<sha2::Sha256 as sha2::Digest>::new_with_prefix(content)).into(),
    ])
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        fs::copy(entry.path(), to.join(entry.file_name()))?;
    }
    Ok(())
}

#[test]
fn a_game_on_a_drive_stays_in_the_library_while_its_drive_is_away() -> TestResult {
    let console = Console::new()?;
    let game = console.game_at(console.drive()?, "a")?;
    assert_eq!(game.place, console.drive()?);
    let content = &game.reachable_files()?.content;
    assert!(content.starts_with(console.path("drive/games")));
    assert_eq!(fs::read(content)?, b"a");
    assert_eq!(console.dirs("hearth/library")?, []);
    let play = console
        .library
        .set_favourite(&console.player, &game.id, true)?;
    assert!(play.ok_or("no such game")?.favourite);

    console.disconnect()?;
    let away = console.game("a")?;
    assert_eq!(away.files, None);
    assert!(matches!(away.reachable_files(), Err(Error::DriveAway)));
    assert_eq!(fs::read(away.cover.as_ref().ok_or("no cover")?)?, PNG);
    assert_eq!(
        Game {
            files: game.files.clone(),
            ..away
        },
        game
    );
    assert_eq!(console.library.free_space(console.drive()?)?, None);

    // It may be mounted elsewhere the next time.
    fs::rename(console.path("drive"), console.path("moved"))?;
    assert!(console.connect_at("moved")?);
    let back = console.game("a")?;
    assert_eq!(fs::read(&back.reachable_files()?.content)?, b"a");
    Ok(())
}

#[test]
fn only_a_drive_that_the_console_prepared_is_connected_and_once() -> TestResult {
    let console = Console::new()?;
    let other = console.path("other");
    assert!(
        !console
            .library
            .connect_drive(&OTHER.parse()?, &other, File::open(&other)?)?
    );
    assert!(!console.connect_at("other")?);
    assert_eq!(fs::read_dir(&other)?.count(), 0);
    fs::create_dir(other.join("games"))?;
    assert!(
        !console
            .library
            .add_drive(&OTHER.parse()?, &File::open(&other)?, "Used", 1_000)?
    );
    let drive = |connected| -> TestResult<_> {
        Ok([GamesDrive {
            id: DRIVE.parse()?,
            model: "Fast 1 TB".to_owned(),
            size: 1_000,
            connected,
        }])
    };
    assert_eq!(console.library.drives()?, drive(true)?);
    console.disconnect()?;
    assert_eq!(console.library.drives()?, drive(false)?);
    for id in [
        "",
        "0c2ff6b7",
        "0c2ff6b74b1c4e1a9d2e1f0a5c3b7d90",
        "0c2ff6b7-4b1c-4e1a-9d2e-1f0a5c3b7dzz",
    ] {
        assert!(id.parse::<GamesDriveId>().is_err(), "{id}");
    }
    assert_eq!(DRIVE.parse::<GamesDriveId>()?.to_string(), DRIVE);
    Ok(())
}

#[test]
fn a_game_is_removed_from_its_drive_once_that_is_there() -> TestResult {
    let console = Console::new()?;
    let game = console.game_at(console.drive()?, "a")?;
    let save = console
        .library
        .create_save_dir(&console.player, &game.id)?
        .ok_or("no such profile")?;
    fs::write(save.join("save.0"), b"level 2")?;

    console.disconnect()?;
    assert!(matches!(
        console.library.remove(&game.id, |_| {}),
        Err(Error::DriveAway)
    ));
    assert!(!console.library.delete_save(&console.player, &game.id)?);
    assert!(console.library.saves()?[0].installed);

    console.connect()?;
    assert!(console.library.remove(&game.id, |_| {})?);
    assert_eq!(console.library.games()?, []);
    assert_eq!(console.dirs("drive")?, []);
    assert!(!game.cover.ok_or("no cover")?.exists());
    assert!(!console.library.saves()?[0].installed);
    Ok(())
}

#[test]
fn a_drive_that_comes_back_is_reconciled() -> TestResult {
    let console = Console::new()?;
    let drive = console.drive()?;
    for content in ["gone", "unplaced", "kept"] {
        console.game_at(drive, content)?;
    }
    fs::remove_dir_all(console.path("drive/games").join(id_of("gone").to_string()))?;
    fs::create_dir(console.path("drive/incoming/copy"))?;
    let unknown = console
        .path("drive/games")
        .join(id_of("unknown").to_string());
    fs::create_dir(&unknown)?;
    let console = console.reopen_after(&format!(
        "DELETE FROM drive_games WHERE game = '{}'",
        id_of("unplaced")
    ))?;
    assert_eq!(console.library.games()?.len(), 2);
    assert!(console.connect()?);
    let mut titles: Vec<_> = console
        .library
        .games()?
        .into_iter()
        .map(|game| game.title)
        .collect();
    titles.sort();
    assert_eq!(titles, ["kept", "unplaced"]);
    assert!(unknown.exists());
    assert_eq!(fs::read_dir(console.path("drive/incoming"))?.count(), 0);
    Ok(())
}

#[test]
fn a_drive_that_fails_as_it_comes_back_loses_no_game() -> TestResult {
    let console = Console::new()?;
    let game = console.game_at(console.drive()?, "a")?.id;
    console.disconnect()?;
    let files = console.path("drive/games").join(game.to_string());
    fs::rename(&files, console.path("aside"))?;
    // Reading it fails, for another reason than its absence.
    symlink(&files, &files)?;
    assert!(console.connect().is_err());
    assert_eq!(console.library.games()?.len(), 1);

    fs::remove_file(&files)?;
    fs::rename(console.path("aside"), &files)?;
    assert!(console.connect()?);
    fs::remove_dir_all(console.path("drive"))?;
    assert!(matches!(
        console.library.remove(&game, |_| {}),
        Err(Error::DriveAway)
    ));
    assert_eq!(console.library.games()?.len(), 1);
    Ok(())
}

#[test]
fn a_drive_whose_directories_lead_elsewhere_costs_the_console_nothing() -> TestResult {
    let console = Console::new()?;
    let game = console.game_at(Place::Console, "a")?;
    let save = console
        .library
        .create_save_dir(&console.player, &game.id)?
        .ok_or("no such profile")?
        .join("save.0");
    fs::write(&save, b"level 2")?;
    for (incoming, games) in [
        ("hearth/saves", "aside"),
        ("hearth/library/incoming", "hearth/library/games"),
    ] {
        console.disconnect()?;
        fs::remove_dir_all(console.path("drive"))?;
        fs::create_dir_all(console.path("drive"))?;
        fs::create_dir_all(console.path("aside"))?;
        symlink(console.path(incoming), console.path("drive/incoming"))?;
        symlink(console.path(games), console.path("drive/games"))?;
        assert!(console.connect().is_err());
        assert!(save.is_file());
        assert!(game.reachable_files()?.content.is_file());
    }
    Ok(())
}

#[test]
fn a_drive_mounted_where_another_was_is_not_taken_for_it() -> TestResult {
    let console = Console::new()?;
    let id: GamesDriveId = DRIVE.parse()?;
    let game = console.game_at(console.drive()?, "a")?.id;
    // The other drive, with a copy of the game, takes the place of this one.
    let swap = || -> TestResult {
        fs::rename(console.path("drive"), console.path("gone"))?;
        fs::rename(console.path("other"), console.path("drive"))?;
        Ok(())
    };
    let files = Path::new("games").join(game.to_string());
    fs::create_dir_all(console.path("other/games"))?;
    fs::create_dir(console.path("other/incoming"))?;
    copy_dir(
        &console.path("drive").join(&files),
        &console.path("other").join(&files),
    )?;
    swap()?;
    assert!(matches!(
        console.library.remove(&game, |_| {}),
        Err(Error::DriveAway)
    ));
    assert_eq!(console.dirs("drive")?, [game]);

    // It connects while the other is where it was: only its own files are looked at.
    console.disconnect()?;
    fs::remove_dir_all(console.path("drive").join(&files))?;
    let (path, root) = (console.path("drive"), File::open(console.path("gone"))?);
    assert!(
        !console
            .library
            .add_drive(&OTHER.parse()?, &root, "Used", 1_000)?
    );
    assert!(console.library.connect_drive(&id, &path, root)?);
    let listed = console.library.games()?;
    assert_eq!(listed.len(), 1);
    assert!(listed[0].files.is_none());
    Ok(())
}

#[test]
fn a_game_that_a_version_without_drives_imported_again_leaves_its_drive() -> TestResult {
    let console = Console::new()?;
    let id = console.game_at(console.drive()?, "a")?.id.to_string();
    copy_dir(
        &console.path("drive/games").join(&id),
        &console.path("hearth/library/games").join(&id),
    )?;
    let console = console.reopen_after("UPDATE games SET installed = 1")?;
    assert_eq!(console.game("a")?.place, Place::Console);
    console.connect()?;
    assert_eq!(console.game("a")?.place, Place::Console);
    assert_eq!(console.dirs("drive")?, []);
    Ok(())
}

#[test]
fn a_game_imported_while_its_drive_is_away_leaves_that_drive() -> TestResult {
    let console = Console::new()?;
    let game = console.game_at(console.drive()?, "a")?;
    assert_eq!(console.import(Place::Console)?.already_on_console, 1);
    console.disconnect()?;
    assert_eq!(console.import(Place::Console)?.imported, [game.id]);
    let game = console.game("a")?;
    assert_eq!(game.place, Place::Console);
    assert_eq!(fs::read(game.cover.ok_or("no cover")?)?, PNG);
    assert_eq!(
        fs::read_dir(console.path("hearth/library/covers"))?.count(),
        0
    );
    console.connect()?;
    assert_eq!(console.dirs("drive")?, []);
    assert_eq!(console.game("a")?.place, Place::Console);
    Ok(())
}

#[test]
fn an_import_to_a_drive_that_went_ends_as_its_removal() -> TestResult {
    let console = Console::new()?;
    fs::write(console.path("usb/a.gba"), b"a")?;
    console.disconnect()?;
    let removed = ImportEnd::Interrupted(Interruption::DriveRemoved);
    assert_eq!(console.import(console.drive()?)?.end, removed);

    console.connect()?;
    let incoming = console.path("drive/incoming");
    fs::remove_dir_all(&incoming)?;
    fs::write(&incoming, b"")?;
    let interrupt = Interrupt::new();
    let found = console
        .library
        .scan(&[console.path("usb")], SYSTEMS, &interrupt, |_| {})?
        .ok_or("scan interrupted")?;
    let report = console
        .library
        .import(&found.games, console.drive()?, &interrupt, |_| {
            interrupt.drive_removed();
        });
    assert_eq!(report.end, removed);

    // The storage failed, and the drive did not go.
    let report = console.import(console.drive()?)?;
    assert_eq!(report.not_imported[0].reason, Reason::NotCopied);
    Ok(())
}

#[test]
fn a_game_left_at_two_places_stays_where_it_is_recorded() -> TestResult {
    let console = Console::new()?;
    let on_drive = console.game_at(console.drive()?, "a")?.id;
    let here = console.game_at(Place::Console, "b")?.id;
    let on_console = console.path("hearth/library/games");
    let left = on_console.join(on_drive.to_string());
    copy_dir(
        &console.path("drive/games").join(on_drive.to_string()),
        &left,
    )?;
    let console = console.reopen_after("")?;
    assert!(!left.exists());
    assert_eq!(console.game("a")?.place, console.drive()?);

    let left = console.path("drive/games").join(here.to_string());
    copy_dir(&on_console.join(here.to_string()), &left)?;
    console.connect()?;
    assert!(!left.exists());
    assert_eq!(console.game("b")?.place, Place::Console);
    Ok(())
}

#[test]
fn forgetting_a_drive_removes_its_games_and_keeps_their_history() -> TestResult {
    let console = Console::new()?;
    let game = console.game_at(console.drive()?, "a")?;
    let here = console.game_at(Place::Console, "b")?;
    console
        .library
        .set_favourite(&console.player, &game.id, true)?;
    assert!(!console.library.forget_drive(&DRIVE.parse()?)?);
    console.disconnect()?;
    assert!(console.library.forget_drive(&DRIVE.parse()?)?);
    assert!(!console.library.forget_drive(&DRIVE.parse()?)?);
    assert_eq!(console.library.drives()?, []);
    assert_eq!(console.library.games()?, [here]);
    assert!(!game.cover.ok_or("no cover")?.exists());
    assert!(console.library.history(&console.player)?[&game.id].favourite);
    assert!(!console.connect()?);
    Ok(())
}
