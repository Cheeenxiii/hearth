//! What a device that does not import games knows of them: an import of the files it names,
//! on a console, finds the same game under the same id.

use std::fs;
use std::path::{Path, PathBuf};

use hearth_library::{
    Candidate, DriveContents, Finder, Interrupt, Library, Place, Reason, SystemId,
};

mod image;
mod program;

use image::{RAW_SECTOR, SECTOR, TRACK, cd_chd, playstation, raw, zip};
use program::program;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const DISC_READER: &str = env!("CARGO_BIN_EXE_hearth-disc");

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x40\0\0\0\x40\x08\x06\0\0\0\0\0\0\0\
                     \0\0\0\0IDAT\0\0\0\0";

const PACKAGE: &str = "format = 1\ntitle = \"The Quest\"\nsystem = \"gba\"\ngame = \"quest.gba\"\n";

/// The image of a disc, another one for each `number`.
fn bin(number: u8) -> Vec<u8> {
    [playstation(), vec![number; SECTOR]].concat()
}

/// The sheet of a disc whose track is `file`.
fn cue(file: &str) -> Vec<u8> {
    format!("FILE \"{file}\" BINARY\n  TRACK 01 MODE1/2048\n    INDEX 01 00:00:00\n").into_bytes()
}

fn put(drive: &Path, files: &[(&str, &[u8])]) -> TestResult {
    fs::create_dir_all(drive)?;
    for (path, bytes) in files {
        let path = drive.join(path);
        fs::create_dir_all(path.parent().ok_or("no parent")?)?;
        fs::write(path, bytes)?;
    }
    Ok(())
}

fn find(drive: &Path) -> TestResult<DriveContents> {
    let finder = Finder {
        systems: &SystemId::ALL,
        installers: true,
        disc_reader: Path::new(DISC_READER),
        interrupt: &Interrupt::new(),
    };
    Ok(finder
        .find(&[drive.to_owned()], |_| {})?
        .ok_or("interrupted")?)
}

/// The paths of the sources below their folder.
fn below(game: &Candidate) -> TestResult<Vec<PathBuf>> {
    let sources = game.sources().into_iter();
    Ok(sources
        .map(|source| source.strip_prefix(game.folder()).map(Path::to_owned))
        .collect::<Result<_, _>>()?)
}

/// Checks that `files` hold one game, whose sources are `expected`, and that a console that
/// is given these alone imports it as it was known before.
#[track_caller]
fn assert_sources(files: &[(&str, &[u8])], expected: &[&str]) -> TestResult {
    let dir = tempfile::tempdir()?;
    let [drive, sent, data, catalog] =
        ["drive", "sent", "data", "catalog"].map(|name| dir.path().join(name));
    put(&drive, files)?;
    let found = find(&drive)?;
    let [game] = &found.games[..] else {
        return Err(format!("{found:?}").into());
    };
    let sources = below(game)?;
    assert_eq!(sources, expected.iter().map(Path::new).collect::<Vec<_>>());
    let id = game
        .id(|file| file.digest(&Interrupt::new()))
        .map_err(|reason| format!("{reason:?}"))?;

    for (path, source) in sources.iter().zip(game.sources()) {
        put(
            &sent,
            &[(path.to_str().ok_or("no text")?, &fs::read(source)?)],
        )?;
    }
    fs::create_dir(&catalog)?;
    let library = Library::open(&data, &catalog, Path::new(DISC_READER))?;
    let interrupt = Interrupt::new();
    let received = library
        .scan(&[sent], &SystemId::ALL, &interrupt, |_| {})?
        .ok_or("interrupted")?;
    let report = library.import(&received.games, Place::Console, &interrupt, |_| {});
    assert_eq!(report.imported, [id], "{report:?}");
    let imported = library.game(&id)?.ok_or("no game")?;
    assert_eq!(imported.title, game.title());
    assert_eq!(imported.system, game.system());
    assert_eq!(imported.cover.is_some(), game.read_cover().is_some());
    let covers = files.iter().filter(|(name, _)| name.ends_with(".png"));
    assert_eq!(game.has_cover(), covers.count() > 0);
    if let Some(cover) = game.cover_source() {
        assert!(game.sources().contains(&cover));
    }
    Ok(())
}

#[test]
fn a_game_of_one_file_is_sent_with_the_image_beside_it() -> TestResult {
    assert_sources(
        &[
            ("gba/Quest.gba", b"quest"),
            ("gba/quest.png", PNG),
            ("gba/notes.txt", b"no game"),
        ],
        &["Quest.gba", "quest.png"],
    )?;
    let disc = cd_chd(&raw(&bin(1), 2), RAW_SECTOR, TRACK);
    assert_sources(&[("Disc.chd", &disc)], &["Disc.chd"])
}

#[test]
fn an_archive_is_sent_as_it_is() -> TestResult {
    let archive = zip(&[("a/Quest.gba", b"quest"), ("a/read me.txt", b"")])?;
    assert_sources(
        &[("Quest.zip", &archive), ("Quest.png", PNG)],
        &["Quest.zip", "Quest.png"],
    )?;
    let sheet = cue("disc.bin");
    let archive = zip(&[("Disc.cue", &sheet), ("disc.bin", &bin(1))])?;
    assert_sources(&[("Disc.zip", &archive)], &["Disc.zip"])?;
    let package = zip(&[("hearth.toml", PACKAGE.as_bytes()), ("quest.gba", b"quest")])?;
    assert_sources(&[("file.hearth", &package)], &["file.hearth"])
}

#[test]
fn a_sheet_is_sent_with_its_tracks_under_the_names_of_the_drive() -> TestResult {
    assert_sources(
        &[
            ("ps1/Disc.cue", &cue("disc.BIN")),
            ("ps1/Disc.bin", &bin(1)),
            ("ps1/Disc.SBI", b"SBI\0"),
            ("ps1/other.bin", b"of no sheet"),
        ],
        &["Disc.cue", "Disc.bin", "Disc.SBI"],
    )
}

#[test]
fn a_set_is_sent_with_its_list_and_all_its_discs() -> TestResult {
    let (one, two) = (bin(1), bin(2));
    let [sheet_one, sheet_two] = ["1.bin", "2.bin"].map(cue);
    assert_sources(
        &[
            ("Quest.m3u", b"CD1/one.cue\nCD2/two.cue\n"),
            ("Quest.png", PNG),
            ("CD1/one.cue", &sheet_one),
            ("CD1/1.bin", &one),
            ("CD2/two.cue", &sheet_two),
            ("CD2/2.bin", &two),
        ],
        &[
            "Quest.m3u",
            "CD1/one.cue",
            "CD1/1.bin",
            "CD2/two.cue",
            "CD2/2.bin",
            "Quest.png",
        ],
    )?;
    assert_sources(
        &[
            ("Quest (Disc 1).cue", &sheet_one),
            ("1.bin", &one),
            ("Quest (Disc 2).cue", &sheet_two),
            ("2.bin", &two),
        ],
        &["Quest (Disc 1).cue", "1.bin", "Quest (Disc 2).cue", "2.bin"],
    )
}

#[test]
fn a_windows_game_is_sent_in_its_folder() -> TestResult {
    assert_sources(
        &[
            ("pc/Star Quest/StarQuest.exe", &program(300)),
            ("pc/Star Quest/Data/Levels.pak", b"the levels"),
            ("pc/Star Quest/Thumbs.db", b"litter"),
            ("pc/Star Quest.png", PNG),
        ],
        &[
            "Star Quest/StarQuest.exe",
            "Star Quest/Data/Levels.pak",
            "Star Quest.png",
        ],
    )
}

#[test]
fn games_that_look_the_same_are_all_found() -> TestResult {
    let dir = tempfile::tempdir()?;
    put(
        dir.path(),
        &[("a/Game.gba", b"one"), ("b/Game.gba", b"two")],
    )?;
    assert_eq!(find(dir.path())?.games.len(), 2);
    Ok(())
}

#[test]
fn a_damaged_entry_has_no_digest() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut archive = zip(&[("Quest.gba", b"quest")])?;
    let data = archive.windows(9).position(|name| name == b"Quest.gba");
    archive[data.ok_or("no entry")? + 9] ^= 1;
    put(dir.path(), &[("Quest.zip", &archive)])?;
    let found = find(dir.path())?;
    let id = found.games[0].id(|file| file.digest(&Interrupt::new()));
    assert_eq!(id, Err(Reason::Damaged));
    Ok(())
}
