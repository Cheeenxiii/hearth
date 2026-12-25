//! Games on discs: `.sbi` files, sets with and without a `.m3u`, and sets that complete a
//! game imported before.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use hearth_games::{GameId, ProfileId, SystemId};
use hearth_library::{
    DriveContents, Game, ImportEnd, ImportEvent, ImportReport, Interrupt, Interruption, Library,
    Place, Reason,
};
use rusqlite::Connection;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

mod image;
mod program;

use image::{RAW_SECTOR, SECTOR, TRACK, cd_chd, iso, playstation, raw, zip};
use program::program;

type TestResult = Result<(), Box<dyn std::error::Error>>;

static ONE: LazyLock<Vec<u8>> = LazyLock::new(|| chd(1));
static TWO: LazyLock<Vec<u8>> = LazyLock::new(|| chd(2));
static THREE: LazyLock<Vec<u8>> = LazyLock::new(|| chd(3));
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x40\0\0\0\x40\x08\x06\0\0\0\0\0\0\0\
                     \0\0\0\0IDAT\0\0\0\0";

/// The headers of a 64 by 48 baseline JPEG image.
const JPEG: &[u8] =
    b"\xff\xd8\xff\xe0\0\x04\0\0\xff\xc0\0\x0b\x08\0\x30\0\x40\x01\x01\x11\0\xff\xd9";

/// The image of a disc, another one for each `number`.
fn bin(number: u8) -> Vec<u8> {
    [playstation(), vec![number; SECTOR]].concat()
}

/// The same disc in one file.
fn chd(number: u8) -> Vec<u8> {
    cd_chd(&raw(&bin(number), 2), RAW_SECTOR, TRACK)
}

/// The sheet of a disc whose track is `file`.
fn cue(file: &str) -> Vec<u8> {
    format!("FILE \"{file}\" BINARY\n  TRACK 01 MODE1/2048\n    INDEX 01 00:00:00\n").into_bytes()
}

struct Console {
    dir: TempDir,
    library: Library,
}

impl Console {
    /// A console, and a drive with `files`.
    fn with(files: &[(&str, &[u8])]) -> Result<Self, Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        fs::create_dir_all(dir.path().join("drive"))?;
        let library = open(dir.path())?;
        let console = Self { dir, library };
        console.put(files)?;
        Ok(console)
    }

    /// The console, started again after `change` to its files.
    fn reopen_after(
        self,
        change: impl FnOnce(&Path) -> TestResult,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let Self { dir, library } = self;
        drop(library);
        change(dir.path())?;
        let library = open(dir.path())?;
        Ok(Self { dir, library })
    }

    fn drive(&self) -> PathBuf {
        self.dir.path().join("drive")
    }

    fn put(&self, files: &[(&str, &[u8])]) -> Result<(), std::io::Error> {
        for (relative, bytes) in files {
            let path = self.drive().join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, bytes)?;
        }
        Ok(())
    }

    /// Replaces what the drive holds.
    fn swap_drive(&self, files: &[(&str, &[u8])]) -> Result<(), std::io::Error> {
        fs::remove_dir_all(self.drive())?;
        fs::create_dir(self.drive())?;
        self.put(files)
    }

    fn scan(&self) -> Result<DriveContents, Box<dyn std::error::Error>> {
        Ok(self
            .library
            .scan(&[self.drive()], &[SystemId::Ps1], &Interrupt::new(), |_| {})?
            .ok_or("scan interrupted")?)
    }

    fn import(&self) -> Result<ImportReport, Box<dyn std::error::Error>> {
        Ok(self.library.import(
            &self.scan()?.games,
            Place::Console,
            &Interrupt::new(),
            |_| {},
        ))
    }

    fn game(&self, id: GameId) -> Result<Game, Box<dyn std::error::Error>> {
        Ok(self.library.game(&id)?.ok_or("not on the console")?)
    }

    fn only_game(&self) -> Result<Game, Box<dyn std::error::Error>> {
        let mut games = self.library.games()?;
        assert_eq!(games.len(), 1);
        Ok(games.pop().ok_or("no game")?)
    }

    /// A save of `game`, by a new profile.
    fn save(&self, game: GameId) -> Result<ProfileId, Box<dyn std::error::Error>> {
        let profile = self.library.create_profile("1")?.id;
        let dir = self
            .library
            .create_save_dir(&profile, &game)?
            .ok_or("no such profile")?;
        fs::write(dir.join("save.0"), b"progress")?;
        Ok(profile)
    }
}

fn open(root: &Path) -> Result<Library, hearth_library::Error> {
    let disc_reader = Path::new(env!("CARGO_BIN_EXE_hearth-disc"));
    Library::open(&root.join("hearth"), &root.join("catalog"), disc_reader)
}

fn id(files: &[&[u8]]) -> GameId {
    GameId::of_files(
        files
            .iter()
            .map(|bytes| Sha256::digest(bytes).into())
            .collect(),
    )
}

/// The files of a game below its `content/`, in order.
fn content(game: &Game) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let root = game
        .reachable_files()?
        .content_dir
        .as_deref()
        .ok_or("a game of one file")?;
    let mut files = Vec::new();
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push(path.strip_prefix(root)?.to_string_lossy().into_owned());
            }
        }
    }
    files.sort();
    Ok(files)
}

#[test]
fn an_sbi_file_comes_with_its_disc_and_leaves_the_id() -> TestResult {
    let console = Console::with(&[
        ("a/Game.cue", &cue("Game.bin")),
        ("a/Game.bin", &bin(1)),
        ("a/GAME.SBI", b"SBI\0"),
        ("b/Disc.CHD", &TWO),
        ("b/disc.sbi", b"SBI\0"),
        ("b/other.sbi", b"SBI\0"),
        ("c/Plain.chd", &THREE),
    ])?;
    let report = console.import()?;
    assert_eq!(report.imported.len(), 3);
    assert_eq!(
        content(&console.game(id(&[&bin(1)]))?)?,
        ["Game.bin", "Game.cue", "Game.sbi"]
    );
    let disc = console.game(id(&[&TWO]))?;
    assert_eq!(content(&disc)?, ["Disc.CHD", "Disc.sbi"]);
    assert!(
        disc.reachable_files()?
            .content
            .ends_with("content/Disc.CHD")
    );
    assert_eq!(
        console.game(id(&[&THREE]))?.reachable_files()?.content_dir,
        None
    );
    Ok(())
}

#[test]
fn a_list_and_its_discs_are_one_game() -> TestResult {
    let console = Console::with(&[
        (
            "Game.m3u",
            b"\xef\xbb\xbf#EXTM3U\r\n CD1/One.cue \r\n\r\ntwo.chd\r\nThree.chd",
        ),
        ("cd1/ONE.CUE", &cue("Track.bin")),
        ("cd1/track.BIN", &bin(1)),
        ("cd1/one.SBI", b"SBI\0"),
        ("Two.chd", &TWO),
        ("Three.chd", &THREE),
        ("Alone.chd", &chd(4)),
        ("Music.m3u", b"song.mp3\n"),
    ])?;
    let found = console.scan()?;
    assert_eq!(found.refused, []);
    let titles: Vec<_> = found.games.iter().map(|game| game.title()).collect();
    assert_eq!(titles, ["Alone", "Game"]);

    console.import()?;
    let game = console.game(id(&[&bin(1), &TWO, &THREE]))?;
    assert_eq!(
        content(&game)?,
        [
            "CD1/One.cue",
            "CD1/One.sbi",
            "CD1/Track.bin",
            "Game.m3u",
            "Three.chd",
            "two.chd"
        ]
    );
    assert!(
        game.reachable_files()?
            .content
            .ends_with("content/Game.m3u")
    );
    assert_eq!(
        fs::read_to_string(&game.reachable_files()?.content)?,
        "CD1/One.cue\ntwo.chd\nThree.chd\n"
    );
    assert!(
        console
            .scan()?
            .games
            .iter()
            .all(|game| game.already_on_console())
    );
    Ok(())
}

#[test]
fn a_list_that_lacks_a_disc_is_damaged_and_one_that_is_no_set_refused() -> TestResult {
    let console = Console::with(&[
        ("a/Lacks.m3u", b"One.chd\nTwo.chd"),
        ("a/One.chd", &ONE),
        ("b/Mixed.m3u", b"One.chd\nsong.mp3"),
        ("b/One.chd", &ONE),
        ("c/Leaves.m3u", b"../a/One.chd"),
        ("d/Many.m3u", "One.chd\n".repeat(100).as_bytes()),
        ("d/One.chd", &ONE),
        ("e/Twice.m3u", b"One.chd\nTwo.chd\nOne.chd"),
        ("e/One.chd", &ONE),
        ("e/Two.chd", &TWO),
    ])?;
    let found = console.scan()?;
    assert_eq!(found.games, []);
    let mut refused: Vec<_> = found
        .refused
        .iter()
        .map(|refused| (refused.file.file.as_str(), refused.reason))
        .collect();
    refused.sort_by_key(|(file, _)| *file);
    assert_eq!(
        refused,
        [
            ("Lacks.m3u", Reason::Damaged),
            ("Leaves.m3u", Reason::NotRecognised),
            ("Many.m3u", Reason::NotRecognised),
            ("Mixed.m3u", Reason::NotRecognised),
            ("Twice.m3u", Reason::NotRecognised),
        ]
    );
    Ok(())
}

#[test]
fn numbered_discs_are_one_game_with_a_list_the_import_writes() -> TestResult {
    let files: [(&str, &[u8]); 8] = [
        ("Quest (Europe) (Disc 2).cue", &cue("2.bin")),
        ("Quest (Europe) (Disc 1).cue", &cue("1.bin")),
        ("Quest (Europe) (Disc 1).sbi", b"SBI\0"),
        ("1.bin", &bin(1)),
        ("2.bin", &bin(2)),
        ("Quest (Europe).png", PNG),
        ("Other (Disc 1).cue", &cue("3.bin")),
        ("3.bin", &bin(3)),
    ];
    let console = Console::with(&files)?;
    let found = console.scan()?;
    assert_eq!(found.refused, []);
    let titles: Vec<_> = found.games.iter().map(|game| game.title()).collect();
    assert_eq!(titles, ["Other", "Quest"]);
    console.import()?;
    let game = console.game(id(&[&bin(1), &bin(2)]))?;
    assert_eq!(fs::read(game.cover.as_deref().ok_or("no cover")?)?, PNG);
    assert!(
        game.reachable_files()?
            .content
            .ends_with("content/game.m3u")
    );
    assert_eq!(
        fs::read_to_string(&game.reachable_files()?.content)?,
        "Quest (Europe) (Disc 1).cue\nQuest (Europe) (Disc 2).cue\n"
    );
    assert_eq!(content(&game)?.len(), 6);
    assert_eq!(console.scan()?.new_games().count(), 0);

    // The same discs in an archive, and in one with a list.
    console.library.remove(&game.id, |_| {})?;
    let nested: Vec<_> = files
        .iter()
        .map(|(name, bytes)| (format!("In/{name}"), *bytes))
        .collect();
    let mut entries: Vec<_> = nested
        .iter()
        .map(|(name, bytes)| (name.as_str(), *bytes))
        .collect();
    console.swap_drive(&[("quest.zip", &zip(&entries)?)])?;
    assert_eq!(console.scan()?.games.len(), 2);
    assert_eq!(console.import()?.imported, [id(&[&bin(1), &bin(2)])]);
    assert!(console.game(game.id)?.cover.is_some());

    console.library.remove(&game.id, |_| {})?;
    entries.push((
        "In/Quest.m3u",
        b"Quest (Europe) (Disc 1).cue\nQuest (Europe) (Disc 2).cue",
    ));
    entries.push(("Songs.m3u", b"song.mp3"));
    console.swap_drive(&[("quest.zip", &zip(&entries)?)])?;
    assert_eq!(console.scan()?.refused, []);
    assert_eq!(console.import()?.imported, [game.id]);
    assert!(
        console
            .game(game.id)?
            .reachable_files()?
            .content
            .ends_with("Quest.m3u")
    );
    Ok(())
}

#[test]
fn an_archive_of_more_lists_than_are_read_is_reported() -> TestResult {
    let lists: Vec<_> = (0..1_001).map(|list| format!("{list}.m3u")).collect();
    let entries: Vec<_> = lists
        .iter()
        .map(|name| (name.as_str(), b"song.mp3".as_slice()))
        .collect();
    let console = Console::with(&[("lists.zip", &zip(&entries)?)])?;
    let found = console.scan()?;
    assert_eq!((found.games.len(), found.refused.len()), (0, 1));
    assert_eq!(found.refused[0].file.file, "lists.zip");
    Ok(())
}

#[test]
fn a_set_names_the_disc_at_fault() -> TestResult {
    let console = Console::with(&[
        ("G (Disc 1).cue", &cue("1.bin")),
        ("G (Disc 2).cue", &cue("2.bin")),
        ("1.bin", &bin(1)),
    ])?;
    let found = console.scan()?;
    assert_eq!(found.games, []);
    assert_eq!(found.refused.len(), 1);
    assert_eq!(found.refused[0].file.file, "G (Disc 2).cue");
    assert_eq!(found.refused[0].reason, Reason::Damaged);
    Ok(())
}

#[test]
fn a_set_copied_in_part_goes_on() -> TestResult {
    let console = Console::with(&[("G (Disc 1).chd", &ONE), ("G (Disc 2).chd", &TWO)])?;
    let list = "G (Disc 1).chd\nG (Disc 2).chd\n".len();
    let first = (list + ONE.len()) as u64;
    let interrupt = Interrupt::new();
    let report = console.library.import(
        &console.scan()?.games,
        Place::Console,
        &interrupt,
        |event| {
            if matches!(event, ImportEvent::Progress { copied, .. } if copied > first) {
                interrupt.drive_removed();
            }
        },
    );
    assert_eq!(
        report.end,
        ImportEnd::Interrupted(Interruption::DriveRemoved)
    );
    let mut there = 0;
    console.library.import(
        &console.scan()?.games,
        Place::Console,
        &Interrupt::new(),
        |event| {
            if let ImportEvent::Progress { kept, .. } = event {
                there = kept;
            }
        },
    );
    assert_eq!(there, first);
    assert_eq!(console.only_game()?.id, id(&[&ONE, &TWO]));
    Ok(())
}

#[test]
fn a_set_completes_the_disc_on_the_console_and_keeps_its_saves() -> TestResult {
    let console = Console::with(&[("G (Disc 1).chd", &ONE), ("G (Disc 1).png", PNG)])?;
    console.import()?;
    let alone = console.only_game()?;
    assert_eq!(alone.id, id(&[&ONE]));
    let profile = console.save(alone.id)?;

    // Two discs, then three.
    let set: [(&str, &[u8]); 2] = [("G (Disc 1).chd", &ONE), ("G (Disc 2).chd", &TWO)];
    console.swap_drive(&set)?;
    assert_eq!(console.import()?.imported, [alone.id]);
    let game = console.only_game()?;
    assert_eq!(game.id, alone.id);
    assert_eq!(content(&game)?.len(), 3);
    assert_eq!(fs::read(game.cover.as_deref().ok_or("no cover")?)?, PNG);
    assert!(!alone.reachable_files()?.content.exists());
    console.put(&[("G (Disc 3).chd", &THREE)])?;
    assert_eq!(console.import()?.imported, [alone.id]);

    let console = console.reopen_after(|_| Ok(()))?;
    let game = console.only_game()?;
    assert_eq!(content(&game)?.len(), 4);
    let saves = console.library.saves()?;
    assert_eq!(saves.len(), 1);
    assert_eq!((saves[0].profile, saves[0].game), (profile, game.id));
    let incoming = console.dir.path().join("hearth/library/incoming");
    assert_eq!(fs::read_dir(incoming)?.count(), 0);

    // Neither the whole set, renamed, nor less of it changes the game.
    console.swap_drive(&[
        ("all/H (Disc 1).chd", &ONE),
        ("all/H (Disc 2).chd", &TWO),
        ("all/H (Disc 3).chd", &THREE),
        ("one/One.chd", &ONE),
    ])?;
    let report = console.import()?;
    assert_eq!((report.imported.len(), report.already_on_console), (0, 2));
    assert_eq!(console.only_game()?, game);
    Ok(())
}

#[test]
fn discs_whose_names_the_console_cannot_keep_stay_apart() -> TestResult {
    let console = Console::with(&[
        ("G\n (Disc 1).chd", &ONE),
        ("G\n (Disc 2).chd", &TWO),
        ("Line\nbreak.chd", &THREE),
        ("Line\nbreak.sbi", b"SBI\0"),
    ])?;
    let found = console.scan()?;
    assert_eq!(found.games.len(), 2);
    let refused: Vec<_> = found.refused.iter().map(|refused| refused.reason).collect();
    assert_eq!(refused, [Reason::NotRecognised]);
    assert_eq!(console.import()?.imported.len(), 2);
    Ok(())
}

#[test]
fn a_game_completed_keeps_its_title_and_its_cover_unless_it_is_gone() -> TestResult {
    let console = Console::with(&[("One.chd", &ONE), ("One.png", PNG)])?;
    console.import()?;
    let set: [(&str, &[u8]); 3] = [
        ("G (Disc 1).chd", &ONE),
        ("G (Disc 2).chd", &TWO),
        ("G.jpg", JPEG),
    ];
    console.swap_drive(&set)?;
    console.import()?;
    let game = console.only_game()?;
    assert_eq!(game.title, "One");
    let cover = game.cover.ok_or("no cover")?;
    assert_eq!(fs::read(&cover)?, PNG);
    assert!(!cover.with_extension("jpg").exists());

    fs::remove_file(cover)?;
    console.put(&[("G (Disc 3).chd", &THREE)])?;
    console.import()?;
    let game = console.only_game()?;
    assert_eq!(content(&game)?.len(), 4);
    assert_eq!(fs::read(game.cover.ok_or("no cover")?)?, JPEG);
    Ok(())
}

#[test]
fn a_power_cut_after_the_swap_leaves_the_save_and_a_set_to_import_again() -> TestResult {
    let console = Console::with(&[("G (Disc 1).chd", &ONE)])?;
    console.import()?;
    let alone = console.only_game()?;
    console.save(alone.id)?;
    let before = |root: &Path| root.join("before.sqlite");
    let record = |root: &Path| root.join("hearth/library/library.sqlite");
    let console = console.reopen_after(|root| {
        fs::copy(record(root), before(root))?;
        Ok(())
    })?;
    console.put(&[("G (Disc 2).chd", &TWO)])?;
    console.import()?;
    let console = console.reopen_after(|root| {
        fs::copy(before(root), record(root))?;
        Ok(())
    })?;
    assert_eq!(console.library.games()?, []);
    assert_eq!(console.library.saves()?.len(), 1);
    assert_eq!(console.import()?.imported, [alone.id]);
    assert_eq!(content(&console.only_game()?)?.len(), 3);
    Ok(())
}

#[test]
fn a_set_completes_a_disc_recorded_by_an_earlier_version() -> TestResult {
    let console = Console::with(&[("One.chd", &ONE)])?;
    console.import()?;
    let console = console.reopen_after(|root| {
        let db = Connection::open(root.join("hearth/library/library.sqlite"))?;
        Ok(db.execute_batch("DROP TABLE disc_files; PRAGMA user_version = 1;")?)
    })?;
    console.swap_drive(&[("G (Disc 1).chd", &ONE), ("G (Disc 2).chd", &TWO)])?;
    assert_eq!(console.import()?.imported, [id(&[&ONE])]);
    Ok(())
}

#[test]
fn a_damaged_record_of_a_set_leaves_that_set_and_completes_others() -> TestResult {
    let console = Console::with(&[("G (Disc 1).chd", &ONE), ("G (Disc 3).chd", &THREE)])?;
    console.import()?;
    let whole = console.only_game()?;
    let console = console.reopen_after(|root| {
        let db = Connection::open(root.join("hearth/library/library.sqlite"))?;
        db.execute("UPDATE disc_files SET digests = substr(digests, 1, 40)", [])?;
        Ok(())
    })?;
    console.swap_drive(&[("Two.chd", &TWO)])?;
    console.import()?;
    console.swap_drive(&[("H (Disc 1).chd", &ONE), ("H (Disc 2).chd", &TWO)])?;
    assert_eq!(console.import()?.imported, [id(&[&TWO])]);
    assert_eq!(console.game(whole.id)?, whole);
    Ok(())
}

#[test]
fn a_set_completes_a_game_removed_from_the_console() -> TestResult {
    let console = Console::with(&[("One.chd", &ONE)])?;
    console.import()?;
    console.library.remove(&id(&[&ONE]), |_| {})?;
    console.swap_drive(&[
        ("Set.m3u", b"1.chd\n2.chd"),
        ("1.chd", &ONE),
        ("2.chd", &TWO),
    ])?;
    console.import()?;
    assert_eq!(console.only_game()?.id, id(&[&ONE]));
    Ok(())
}

#[test]
fn a_set_with_another_disc_is_another_game() -> TestResult {
    let console = Console::with(&[("1.chd", &ONE)])?;
    console.import()?;
    console.swap_drive(&[("a.m3u", b"1.chd\n2.chd"), ("1.chd", &ONE), ("2.chd", &TWO)])?;
    console.import()?;
    console.swap_drive(&[
        ("b.m3u", b"1.chd\n3.chd"),
        ("1.chd", &ONE),
        ("3.chd", &THREE),
    ])?;
    assert_eq!(console.import()?.imported, [id(&[&ONE, &THREE])]);
    assert_eq!(content(&console.game(id(&[&ONE]))?)?.len(), 3);
    Ok(())
}

#[test]
fn of_several_games_a_set_completes_the_one_with_a_save() -> TestResult {
    let console = Console::with(&[("One.chd", &ONE), ("Two.chd", &TWO)])?;
    console.import()?;
    console.save(id(&[&TWO]))?;
    let set: [(&str, &[u8]); 2] = [("G (Disc 1).chd", &ONE), ("G (Disc 2).chd", &TWO)];
    console.swap_drive(&set)?;
    assert_eq!(console.import()?.imported, [id(&[&TWO])]);
    assert_eq!(console.library.games()?.len(), 2, "the other stays");

    let console = Console::with(&[("One.chd", &ONE), ("Two.chd", &TWO)])?;
    console.import()?;
    console.swap_drive(&set)?;
    assert_eq!(console.import()?.imported, [id(&[&ONE])], "the first disc");
    Ok(())
}

#[test]
fn a_set_completes_a_game_whose_record_was_lost() -> TestResult {
    let console = Console::with(&[("One.chd", &ONE)])?;
    console.import()?;
    let alone = console.only_game()?;
    let console = console.reopen_after(|root| {
        let sha1: String = Sha1::digest(&*ONE)
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect();
        fs::create_dir_all(root.join("catalog"))?;
        fs::write(
            root.join("catalog/ps1.dat"),
            format!("game (\n\tname \"One\"\n\trom ( name \"One.chd\" size 1 sha1 {sha1} )\n)"),
        )?;
        Ok(fs::remove_file(root.join("hearth/library/library.sqlite"))?)
    })?;
    assert_eq!(console.only_game()?.id, alone.id);
    console.swap_drive(&[("G (Disc 1).chd", &ONE), ("G (Disc 2).chd", &TWO)])?;
    assert_eq!(console.import()?.imported, [alone.id]);
    assert_eq!(content(&console.only_game()?)?.len(), 3);
    Ok(())
}

#[test]
fn numbered_discs_of_a_console_that_does_not_change_them_stay_apart() -> TestResult {
    let track = TRACK.replace("MODE2_RAW", "MODE1");
    let disc = |number| {
        let image = [iso("PSP GAME", None), vec![number; SECTOR]].concat();
        cd_chd(&image, SECTOR, &track)
    };
    let console = Console::with(&[("G (Disc 1).chd", &disc(1)), ("G (Disc 2).chd", &disc(2))])?;
    let found = console
        .library
        .scan(
            &[console.drive()],
            &[SystemId::Ps1, SystemId::Psp],
            &Interrupt::new(),
            |_| {},
        )?
        .ok_or("scan interrupted")?;
    assert_eq!((found.games.len(), found.refused.len()), (2, 0));
    Ok(())
}

/// The discs of a set make an emulator of the folder they are in, not of the one beside them.
#[test]
fn a_set_is_beside_a_windows_game_or_in_an_emulator() -> TestResult {
    let console = Console::with(&[
        ("Games/Saga (Disc 1).chd", &ONE),
        ("Games/Saga (Disc 2).chd", &TWO),
        ("Games/Castle/castle.exe", &program(300)),
        ("Games/Castle/data", b"rooms"),
        ("Games/Emulator/emulator.exe", &program(300)),
        ("Games/Emulator/Quest (Disc 1).chd", &ONE),
        ("Games/Emulator/Quest (Disc 2).chd", &THREE),
    ])?;
    let contents = scan_with_windows(&console)?;
    assert_eq!(titles(&contents), ["Castle", "Quest", "Saga"]);
    Ok(())
}

/// A folder is an emulator's by a disc of a set that is damaged, or whose list is elsewhere.
#[test]
fn a_disc_that_is_no_game_by_itself_still_makes_an_emulator() -> TestResult {
    let damaged = Console::with(&[
        ("Emulator/emulator.exe", &program(300)),
        ("Emulator/Saga (Disc 1).chd", &ONE),
        ("Emulator/Saga (Disc 2).chd", b"damaged"),
    ])?;
    let contents = scan_with_windows(&damaged)?;
    assert!(contents.games.is_empty());
    let refused: Vec<_> = contents.refused.iter().map(|it| &it.file.file).collect();
    assert_eq!(refused, ["Saga (Disc 2).chd"]);

    let listed_outside = Console::with(&[
        ("Saga.m3u", b"Emulator/one.chd\nEmulator/two.chd\n"),
        ("Emulator/emulator.exe", &program(300)),
        ("Emulator/one.chd", &ONE),
        ("Emulator/two.chd", &TWO),
    ])?;
    let contents = scan_with_windows(&listed_outside)?;
    assert_eq!(titles(&contents), ["Saga"]);
    Ok(())
}

/// The discs of a set in an archive count too.
#[test]
fn a_damaged_set_in_an_archive_makes_an_emulator() -> TestResult {
    let set = zip(&[
        ("Saga (Disc 1).cue", &cue("one.bin")),
        ("one.bin", &bin(1)),
        ("Saga (Disc 2).cue", &cue("two.bin")),
    ])?;
    let console = Console::with(&[
        ("Emulator/emulator.exe", &program(300)),
        ("Emulator/Saga.zip", &set),
    ])?;
    let contents = scan_with_windows(&console)?;
    assert!(contents.games.is_empty());
    let refused: Vec<_> = contents.refused.iter().map(|it| &it.file.entry).collect();
    assert_eq!(refused, [&Some("Saga (Disc 2).cue".to_owned())]);
    Ok(())
}

/// A Windows game may come with a list of its music.
#[test]
fn a_list_of_music_makes_no_emulator() -> TestResult {
    let music = b"FILE \"track.wav\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n";
    let console = Console::with(&[
        ("Quest/Quest.exe", &program(300)),
        ("Quest/music.m3u", b"soundtrack.cue\n"),
        ("Quest/soundtrack.cue", music),
        ("Quest/track.wav", b"notes"),
    ])?;
    let contents = scan_with_windows(&console)?;
    assert_eq!(titles(&contents), ["Quest"]);
    assert!(contents.refused.is_empty());
    Ok(())
}

fn scan_with_windows(console: &Console) -> Result<DriveContents, Box<dyn std::error::Error>> {
    let systems = &[SystemId::Ps1, SystemId::Pc];
    Ok(console
        .library
        .scan(&[console.drive()], systems, &Interrupt::new(), |_| {})?
        .ok_or("scan interrupted")?)
}

fn titles(contents: &DriveContents) -> Vec<&str> {
    contents.games.iter().map(|game| game.title()).collect()
}

/// The manifest names the console, which an archive cannot tell from such discs.
#[test]
fn a_package_holds_a_set_of_discs_in_one_file_each() -> TestResult {
    let manifest = |system: &str| {
        format!("format = 1\ntitle = \"Quest\"\nsystem = \"{system}\"\ngame = \"game/quest.m3u\"\n")
    };
    let package = |list: &[u8]| {
        zip(&[
            ("hearth.toml", manifest("ps1").as_bytes()),
            ("game/quest.m3u", list),
            ("game/one.chd", &ONE),
            ("game/two.chd", &TWO),
        ])
    };
    let console = Console::with(&[("a.hearth", &package(b"one.chd\ntwo.chd\n")?)])?;
    assert_eq!(console.import()?.imported, [id(&[&ONE, &TWO])]);
    assert_eq!(
        content(&console.only_game()?)?,
        ["one.chd", "quest.m3u", "two.chd"]
    );

    console.swap_drive(&[("a.hearth", &package(b"one.chd\nthree.chd\n")?)])?;
    assert_eq!(console.scan()?.refused[0].reason, Reason::Damaged);
    Ok(())
}
