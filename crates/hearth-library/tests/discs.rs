//! Games on discs: `.sbi` files, sets with and without a `.m3u`, and sets that complete a
//! game imported before.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use hearth_games::{GameId, ProfileId, SystemId};
use hearth_library::{
    DriveContents, Game, ImportEnd, ImportEvent, ImportReport, Interrupt, Interruption, Library,
    Reason,
};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const ONE: &[u8] = b"the first disc";
const TWO: &[u8] = b"the second";
const THREE: &[u8] = b"the last one";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x40\0\0\0\x40\x08\x06\0\0\0\0\0\0\0\
                     \0\0\0\0IDAT\0\0\0\0";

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
        Ok(self
            .library
            .import(&self.scan()?.games, &Interrupt::new(), |_| {}))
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
    Library::open(&root.join("hearth"), &root.join("catalog"))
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
    let root = game.content_dir.as_deref().ok_or("a game of one file")?;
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

fn zip(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, zip::result::ZipError> {
    let mut writer = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        writer.start_file(*name, SimpleFileOptions::default())?;
        writer.write_all(bytes)?;
    }
    Ok(writer.finish()?.into_inner())
}

#[test]
fn an_sbi_file_comes_with_its_disc_and_leaves_the_id() -> TestResult {
    let console = Console::with(&[
        ("a/Game.cue", b"FILE Game.bin BINARY"),
        ("a/Game.bin", ONE),
        ("a/GAME.SBI", b"SBI\0"),
        ("b/Disc.CHD", TWO),
        ("b/disc.sbi", b"SBI\0"),
        ("b/other.sbi", b"SBI\0"),
        ("c/Plain.pbp", THREE),
    ])?;
    let report = console.import()?;
    assert_eq!(report.imported.len(), 3);
    assert_eq!(
        content(&console.game(id(&[ONE]))?)?,
        ["Game.bin", "Game.cue", "Game.sbi"]
    );
    let disc = console.game(id(&[TWO]))?;
    assert_eq!(content(&disc)?, ["Disc.CHD", "Disc.sbi"]);
    assert!(disc.content.ends_with("content/Disc.CHD"));
    assert_eq!(console.game(id(&[THREE]))?.content_dir, None);
    Ok(())
}

#[test]
fn a_list_and_its_discs_are_one_game() -> TestResult {
    let console = Console::with(&[
        (
            "Game.m3u",
            b"\xef\xbb\xbf#EXTM3U\r\n CD1/One.cue \r\n\r\ntwo.chd\r\nThree.pbp",
        ),
        ("cd1/ONE.CUE", b"FILE \"Track.bin\" BINARY"),
        ("cd1/track.BIN", ONE),
        ("cd1/one.SBI", b"SBI\0"),
        ("Two.chd", TWO),
        ("Three.pbp", THREE),
        ("Alone.chd", b"another game"),
        ("Music.m3u", b"song.mp3\n"),
    ])?;
    let found = console.scan()?;
    assert_eq!(found.refused, []);
    let titles: Vec<_> = found.games.iter().map(|game| game.title()).collect();
    assert_eq!(titles, ["Alone", "Game"]);

    console.import()?;
    let game = console.game(id(&[ONE, TWO, THREE]))?;
    assert_eq!(
        content(&game)?,
        [
            "CD1/One.cue",
            "CD1/One.sbi",
            "CD1/Track.bin",
            "Game.m3u",
            "Three.pbp",
            "two.chd"
        ]
    );
    assert!(game.content.ends_with("content/Game.m3u"));
    assert_eq!(
        fs::read_to_string(&game.content)?,
        "CD1/One.cue\ntwo.chd\nThree.pbp\n"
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
fn a_list_that_lacks_a_disc_is_damaged_and_one_of_other_files_refused() -> TestResult {
    let console = Console::with(&[
        ("a/Lacks.m3u", b"One.chd\nTwo.chd"),
        ("a/One.chd", ONE),
        ("b/Mixed.m3u", b"One.chd\nsong.mp3"),
        ("b/One.chd", ONE),
        ("c/Leaves.m3u", b"../a/One.chd"),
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
            ("Mixed.m3u", Reason::NotRecognised),
        ]
    );
    Ok(())
}

#[test]
fn numbered_discs_are_one_game_with_a_list_the_import_writes() -> TestResult {
    let files: [(&str, &[u8]); 7] = [
        ("Quest (Europe) (Disc 2).cue", b"FILE 2.bin BINARY"),
        ("Quest (Europe) (Disc 1).cue", b"FILE 1.bin BINARY"),
        ("Quest (Europe) (Disc 1).sbi", b"SBI\0"),
        ("1.bin", ONE),
        ("2.bin", TWO),
        ("Quest (Europe).png", PNG),
        ("Other (Disc 1).chd", THREE),
    ];
    let console = Console::with(&files)?;
    let found = console.scan()?;
    assert_eq!(found.refused, []);
    let titles: Vec<_> = found.games.iter().map(|game| game.title()).collect();
    assert_eq!(titles, ["Other", "Quest"]);
    console.import()?;
    let game = console.game(id(&[ONE, TWO]))?;
    assert_eq!(fs::read(game.cover.as_deref().ok_or("no cover")?)?, PNG);
    assert!(game.content.ends_with("content/game.m3u"));
    assert_eq!(
        fs::read_to_string(&game.content)?,
        "Quest (Europe) (Disc 1).cue\nQuest (Europe) (Disc 2).cue\n"
    );
    assert_eq!(content(&game)?.len(), 6);
    assert_eq!(console.scan()?.new_games().count(), 0);

    // The same discs in an archive, and in one with a list.
    console.library.remove(&game.id)?;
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
    assert_eq!(console.import()?.imported, [id(&[ONE, TWO])]);
    assert!(console.game(game.id)?.cover.is_some());

    console.library.remove(&game.id)?;
    entries.push((
        "In/Quest.m3u",
        b"Quest (Europe) (Disc 1).cue\nQuest (Europe) (Disc 2).cue",
    ));
    entries.push(("Songs.m3u", b"song.mp3"));
    console.swap_drive(&[("quest.zip", &zip(&entries)?)])?;
    assert_eq!(console.scan()?.refused, []);
    assert_eq!(console.import()?.imported, [game.id]);
    assert!(console.game(game.id)?.content.ends_with("Quest.m3u"));
    Ok(())
}

#[test]
fn a_set_names_the_disc_at_fault() -> TestResult {
    let console = Console::with(&[
        ("G (Disc 1).cue", b"FILE 1.bin BINARY"),
        ("G (Disc 2).cue", b"FILE 2.bin BINARY"),
        ("1.bin", ONE),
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
    let console = Console::with(&[("G (Disc 1).chd", ONE), ("G (Disc 2).chd", TWO)])?;
    let list = "G (Disc 1).chd\nG (Disc 2).chd\n".len();
    let first = (list + ONE.len()) as u64;
    let interrupt = Interrupt::new();
    let report = console
        .library
        .import(&console.scan()?.games, &interrupt, |event| {
            if matches!(event, ImportEvent::Progress { copied, .. } if copied > first) {
                interrupt.drive_removed();
            }
        });
    assert_eq!(
        report.end,
        ImportEnd::Interrupted(Interruption::DriveRemoved)
    );
    let mut there = 0;
    console
        .library
        .import(&console.scan()?.games, &Interrupt::new(), |event| {
            if let ImportEvent::Progress { kept, .. } = event {
                there = kept;
            }
        });
    assert_eq!(there, first);
    assert_eq!(console.only_game()?.id, id(&[ONE, TWO]));
    Ok(())
}

#[test]
fn a_set_completes_the_disc_on_the_console_and_keeps_its_saves() -> TestResult {
    let mut console = Console::with(&[("G (Disc 1).chd", ONE), ("G (Disc 1).png", PNG)])?;
    console.import()?;
    let alone = console.only_game()?;
    assert_eq!(alone.id, id(&[ONE]));
    let profile = console.save(alone.id)?;

    // Two discs, then three.
    let set: [(&str, &[u8]); 2] = [("G (Disc 1).chd", ONE), ("G (Disc 2).chd", TWO)];
    console.swap_drive(&set)?;
    assert_eq!(console.import()?.imported, [alone.id]);
    let game = console.only_game()?;
    assert_eq!(game.id, alone.id);
    assert_eq!(content(&game)?.len(), 3);
    assert_eq!(fs::read(game.cover.as_deref().ok_or("no cover")?)?, PNG);
    assert!(!alone.content.exists());
    console.put(&[("G (Disc 3).chd", THREE)])?;
    assert_eq!(console.import()?.imported, [alone.id]);

    console.library = open(console.dir.path())?;
    let game = console.only_game()?;
    assert_eq!(content(&game)?.len(), 4);
    let saves = console.library.saves()?;
    assert_eq!(saves.len(), 1);
    assert_eq!((saves[0].profile, saves[0].game), (profile, game.id));
    let incoming = console.dir.path().join("hearth/library/incoming");
    assert_eq!(fs::read_dir(incoming)?.count(), 0);

    // Neither the whole set, renamed, nor less of it changes the game.
    console.swap_drive(&[
        ("all/H (Disc 1).chd", ONE),
        ("all/H (Disc 2).chd", TWO),
        ("all/H (Disc 3).chd", THREE),
        ("one/One.chd", ONE),
    ])?;
    let report = console.import()?;
    assert_eq!((report.imported.len(), report.already_on_console), (0, 2));
    assert_eq!(console.only_game()?, game);
    Ok(())
}

#[test]
fn a_set_completes_a_game_removed_from_the_console() -> TestResult {
    let console = Console::with(&[("One.chd", ONE)])?;
    console.import()?;
    console.library.remove(&id(&[ONE]))?;
    console.swap_drive(&[("Set.m3u", b"1.chd\n2.chd"), ("1.chd", ONE), ("2.chd", TWO)])?;
    console.import()?;
    assert_eq!(console.only_game()?.id, id(&[ONE]));
    Ok(())
}

#[test]
fn a_set_with_another_disc_is_another_game() -> TestResult {
    let console = Console::with(&[("1.chd", ONE)])?;
    console.import()?;
    console.swap_drive(&[("a.m3u", b"1.chd\n2.chd"), ("1.chd", ONE), ("2.chd", TWO)])?;
    console.import()?;
    console.swap_drive(&[("b.m3u", b"1.chd\n3.chd"), ("1.chd", ONE), ("3.chd", THREE)])?;
    assert_eq!(console.import()?.imported, [id(&[ONE, THREE])]);
    assert_eq!(content(&console.game(id(&[ONE]))?)?.len(), 3);
    Ok(())
}

#[test]
fn of_several_games_a_set_completes_the_one_with_a_save() -> TestResult {
    let console = Console::with(&[("One.chd", ONE), ("Two.chd", TWO)])?;
    console.import()?;
    console.save(id(&[TWO]))?;
    let set: [(&str, &[u8]); 2] = [("G (Disc 1).chd", ONE), ("G (Disc 2).chd", TWO)];
    console.swap_drive(&set)?;
    assert_eq!(console.import()?.imported, [id(&[TWO])]);
    assert_eq!(console.library.games()?.len(), 2, "the other stays");

    let console = Console::with(&[("One.chd", ONE), ("Two.chd", TWO)])?;
    console.import()?;
    console.swap_drive(&set)?;
    assert_eq!(console.import()?.imported, [id(&[ONE])], "the first disc");
    Ok(())
}
