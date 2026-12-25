//! Games of several files: found, copied, resumed, removed.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use hearth_games::{GameId, SystemId};
use hearth_library::{
    DISC_READER, DriveContents, Game, ImportEnd, ImportEvent, ImportReport, Interrupt,
    Interruption, Library, Place, Reason,
};
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SYSTEMS: &[SystemId] = &[SystemId::Gba, SystemId::Ps1];

const SHEET: &str = "FILE \"Game (Track 1).bin\" BINARY\r\n  TRACK 01 MODE2/2352\r\n    INDEX 01 00:00:00\r\n\
                     FILE \"Game (Track 2).bin\" BINARY\r\n  TRACK 02 AUDIO\r\n";
const ONE: &[u8] = &playstation(1);

/// The least of a PlayStation disc: its volume descriptor, in sectors as a drive reads
/// them. `mark` tells two of them apart.
const fn playstation(mark: u8) -> [u8; 17 * 2352] {
    const VOLUME: &[u8] = b"\x01CD001\x01\0PLAYSTATION                     ";
    let mut track = [0; 17 * 2352];
    track[0] = mark;
    let start = 16 * 2352;
    track[start + 15] = 2; // the mode
    let mut at = 0;
    while at < VOLUME.len() {
        track[start + 24 + at] = VOLUME[at];
        at += 1;
    }
    track
}
/// Another disc, whose track has the same size.
const OTHER: &[u8] = &playstation(2);
const TWO: &[u8] = b"the music";

/// The sheet of a disc whose one track is the file `name`.
fn sheet(name: &str) -> String {
    format!("FILE \"{name}\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n")
}

struct Console {
    _dir: TempDir,
    drive: PathBuf,
    data: PathBuf,
    catalog: PathBuf,
    library: Library,
}

impl Console {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let drive = dir.path().join("drive");
        let data = dir.path().join("hearth");
        let catalog = dir.path().join("catalog");
        fs::create_dir_all(&drive)?;
        fs::create_dir_all(&data)?;
        fs::create_dir_all(&catalog)?;
        let library = Library::open(&data, &catalog, Path::new(DISC_READER))?;
        Ok(Self {
            _dir: dir,
            drive,
            data,
            catalog,
            library,
        })
    }

    /// A console, and a drive with a disc of two tracks in the folder `Disc`.
    fn with_disc() -> Result<Self, Box<dyn std::error::Error>> {
        let console = Self::new()?;
        console.put("Disc/Game.cue", SHEET.as_bytes())?;
        console.put("Disc/Game (Track 1).bin", ONE)?;
        console.put("Disc/Game (Track 2).bin", TWO)?;
        Ok(console)
    }

    /// Makes the data track `size` bytes long, with nothing after what it holds.
    fn lengthen_track(&self, size: u64) -> std::io::Result<()> {
        File::options()
            .write(true)
            .open(self.drive.join("Disc/Game (Track 1).bin"))?
            .set_len(size)
    }

    fn put(&self, relative: &str, bytes: &[u8]) -> Result<PathBuf, std::io::Error> {
        let path = self.drive.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, bytes)?;
        Ok(path)
    }

    fn scan(&self) -> Result<DriveContents, Box<dyn std::error::Error>> {
        Ok(self
            .library
            .scan(
                std::slice::from_ref(&self.drive),
                SYSTEMS,
                &Interrupt::new(),
                |_| {},
            )?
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

    /// Imports the drive's games, and interrupts once more than `bytes` are copied.
    fn cut_short(
        &self,
        bytes: usize,
        interruption: Interruption,
    ) -> Result<ImportReport, Box<dyn std::error::Error>> {
        let interrupt = Interrupt::new();
        Ok(self
            .library
            .import(&self.scan()?.games, Place::Console, &interrupt, |event| {
                if let ImportEvent::Progress { copied, .. } = event
                    && copied > bytes as u64
                {
                    match interruption {
                        Interruption::Stopped => interrupt.stop(),
                        Interruption::DriveRemoved => interrupt.drive_removed(),
                    }
                }
            }))
    }

    /// Imports the drive's games: the report, and the most bytes that were there before.
    fn resume(&self) -> Result<(ImportReport, u64), Box<dyn std::error::Error>> {
        let mut most = 0;
        let report = self.library.import(
            &self.scan()?.games,
            Place::Console,
            &Interrupt::new(),
            |event| {
                if let ImportEvent::Progress {
                    copied,
                    kept,
                    total,
                } = event
                {
                    assert!(kept <= copied && copied <= total);
                    most = most.max(kept);
                }
            },
        );
        Ok((report, most))
    }

    fn reopen(self) -> Result<Self, Box<dyn std::error::Error>> {
        self.reopen_after(|_| Ok(()))
    }

    /// Closes the library, calls `change` on its database, and opens it again.
    fn reopen_after(
        self,
        change: impl FnOnce(&Path) -> TestResult,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let Self {
            _dir,
            drive,
            data,
            catalog,
            library,
        } = self;
        drop(library);
        change(&data.join("library/library.sqlite"))?;
        let library = Library::open(&data, &catalog, Path::new(DISC_READER))?;
        Ok(Self {
            _dir,
            drive,
            data,
            catalog,
            library,
        })
    }

    fn only_game(&self) -> Result<Game, Box<dyn std::error::Error>> {
        let mut games = self.library.games()?;
        assert_eq!(games.len(), 1);
        Ok(games.pop().ok_or("no game")?)
    }

    fn incoming(&self) -> PathBuf {
        self.data.join("library/incoming")
    }

    /// The files under `incoming/`, by relative path, in order.
    fn left(&self) -> Result<Vec<String>, std::io::Error> {
        files_below(&self.incoming())
    }
}

fn files_below(root: &Path) -> Result<Vec<String>, std::io::Error> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                pending.push(entry.path());
            } else if let Ok(path) = entry.path().strip_prefix(root) {
                files.push(path.to_string_lossy().into_owned());
            }
        }
    }
    files.sort();
    Ok(files)
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn disc_id() -> GameId {
    GameId::of_files(vec![digest(ONE), digest(TWO)])
}

fn zip(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, zip::result::ZipError> {
    let mut writer = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        writer.start_file(*name, SimpleFileOptions::default())?;
        writer.write_all(bytes)?;
    }
    Ok(writer.finish()?.into_inner())
}

/// Changes the bytes of a file and keeps its size and modification time.
fn change_unseen(path: &Path, bytes: &[u8]) -> TestResult {
    let modified = fs::metadata(path)?.modified()?;
    fs::write(path, bytes)?;
    File::options()
        .write(true)
        .open(path)?
        .set_modified(modified)?;
    Ok(())
}

#[test]
fn a_disc_is_one_game_with_all_its_files() -> TestResult {
    let mut console = Console::with_disc()?;
    let sha1: String = sha1::Sha1::digest(ONE)
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect();
    fs::write(
        console.catalog.join("ps1.dat"),
        format!(
            "game (\n\tname \"Ridge, The (Europe)\"\n\trom ( name \"x\" size 1 sha1 {sha1} )\n)\n"
        ),
    )?;
    let png: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x40\0\0\0\x40\x08\x06\0\0\0\0\0\0\0\
                       \0\0\0\0IDAT\0\0\0\0";
    console.put("Disc/Game.png", png)?;

    let found = console.scan()?;
    let size = (SHEET.len() + ONE.len() + TWO.len()) as u64;
    assert_eq!(found.refused, []);
    assert_eq!(found.games.len(), 1);
    assert_eq!(found.games[0].size(), size);
    let report = console.import()?;
    assert_eq!(report.end, ImportEnd::Completed);
    assert_eq!(report.imported, [disc_id()]);
    assert!(console.scan()?.games[0].already_on_console());

    console = console.reopen()?;
    let game = console.only_game()?;
    assert_eq!(game.title, "The Ridge");
    assert_eq!(game.size, size);
    let dir = console
        .data
        .join("library/games")
        .join(disc_id().to_string());
    assert_eq!(
        game.reachable_files()?.content_dir,
        Some(dir.join("content"))
    );
    assert_eq!(
        game.reachable_files()?.content,
        dir.join("content/Game.cue")
    );
    assert_eq!(fs::read(game.cover.ok_or("no cover")?)?, png);
    assert_eq!(
        files_below(&dir)?,
        [
            "content/Game (Track 1).bin",
            "content/Game (Track 2).bin",
            "content/Game.cue",
            "cover.png"
        ]
    );
    assert_eq!(fs::read(dir.join("content/Game (Track 2).bin"))?, TWO);

    assert!(console.library.remove(&disc_id(), |_| {})?);
    assert!(!dir.exists());
    assert_eq!(console.left()?, [""; 0]);
    Ok(())
}

#[test]
fn files_are_found_in_any_case_and_kept_as_the_sheet_names_them() -> TestResult {
    let console = Console::new()?;
    console.put("GAME.CUE", sheet("tracks/one.bin").as_bytes())?;
    console.put("Tracks/ONE.BIN", ONE)?;
    assert_eq!(
        console.import()?.imported,
        [GameId::of_files(vec![digest(ONE)])]
    );
    let dir = console
        .only_game()?
        .reachable_files()?
        .content_dir
        .clone()
        .ok_or("one file")?;
    assert_eq!(files_below(&dir)?, ["GAME.CUE", "tracks/one.bin"]);
    Ok(())
}

#[test]
fn a_game_renamed_on_the_drive_is_the_same_game() -> TestResult {
    let console = Console::with_disc()?;
    console.import()?;
    fs::remove_dir_all(console.drive.join("Disc"))?;
    console.put(
        "Other.cue",
        format!("{}FILE a.bin BINARY\n", sheet("b.bin")).as_bytes(),
    )?;
    console.put("a.bin", TWO)?;
    console.put("b.bin", ONE)?;
    let report = console.import()?;
    assert_eq!(report.imported, []);
    assert_eq!(report.already_on_console, 1);
    assert_eq!(console.left()?, [""; 0]);
    Ok(())
}

#[test]
fn a_disc_that_lacks_a_file_or_leaves_its_folder_is_refused() -> TestResult {
    let console = Console::new()?;
    console.put("outside.bin", ONE)?;
    console.put("d/a.bin", ONE)?;
    for (name, sheet) in [
        ("d/1 missing.cue", "FILE none.bin BINARY"),
        ("d/2 empty.cue", "REM nothing"),
        ("d/3 above.cue", "FILE ../outside.bin BINARY"),
        ("d/4 twice.cue", "FILE a.bin BINARY\nFILE A.BIN BINARY"),
        ("d/5 folder.cue", "FILE . BINARY"),
    ] {
        console.put(name, sheet.as_bytes())?;
    }
    std::os::unix::fs::symlink(
        console.drive.join("outside.bin"),
        console.drive.join("d/link.bin"),
    )?;
    console.put("d/6 link.cue", b"FILE link.bin BINARY")?;
    let found = console.scan()?;
    assert_eq!(found.games, []);
    let mut refused: Vec<_> = found
        .refused
        .into_iter()
        .map(|refused| (refused.file.file, refused.reason))
        .collect();
    refused.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        refused,
        [
            ("1 missing.cue", Reason::Damaged),
            ("2 empty.cue", Reason::Damaged),
            ("3 above.cue", Reason::NotRecognised),
            ("4 twice.cue", Reason::NotRecognised),
            ("5 folder.cue", Reason::NotRecognised),
            ("6 link.cue", Reason::Damaged),
        ]
        .map(|(name, reason)| (name.to_owned(), reason))
    );
    Ok(())
}

#[test]
fn a_disc_the_console_cannot_store_does_not_end_the_import() -> TestResult {
    let console = Console::new()?;
    let long = vec!["x".repeat(200); 6].join("/");
    let long_sheet = format!("FILE {long} BINARY");
    console.put(
        "a.zip",
        &zip(&[
            ("nested.cue", b"FILE x BINARY\nFILE x/y BINARY"),
            ("x", ONE),
            ("x/y", TWO),
            ("long.cue", long_sheet.as_bytes()),
            (&long, ONE),
        ])?,
    )?;
    console.put("good.gba", b"good")?;
    let found = console.scan()?;
    let reasons: Vec<_> = found.refused.iter().map(|refused| refused.reason).collect();
    assert_eq!(reasons, [Reason::NotRecognised; 2]);
    let report = console.import()?;
    assert_eq!(report.not_imported, []);
    assert_eq!(report.imported, [GameId::from_digest(digest(b"good"))]);
    Ok(())
}

#[test]
fn an_archive_of_endless_sheets_is_listed_in_part() -> TestResult {
    let console = Console::new()?;
    let sheet: String = (0..90).map(|n| sheet(&n.to_string())).collect();
    let mut entries: Vec<(String, &[u8])> = (0..90).map(|n| (n.to_string(), ONE)).collect();
    entries.extend((0..200).map(|n| (format!("{n}.cue"), sheet.as_bytes())));
    entries.push(("last.gba".into(), b"good"));
    let entries: Vec<_> = entries
        .iter()
        .map(|(name, bytes)| (name.as_str(), *bytes))
        .collect();
    console.put("a.zip", &zip(&entries)?)?;
    let found = console.scan()?;
    assert_eq!(found.games.len(), 10_000 / 91 + 1);
    assert!(found.games.iter().any(|game| game.title() == "last"));
    assert_eq!(found.refused.len(), 1, "the archive, once");
    Ok(())
}

#[test]
fn a_sheet_with_text_that_is_not_utf8_is_read() -> TestResult {
    let console = Console::new()?;
    console.put(
        "a.cue",
        &[b"TITLE \"Pok\xe9mon\"\n", sheet("a.bin").as_bytes()].concat(),
    )?;
    console.put("a.bin", ONE)?;
    console.put("b.cue", b"FILE \"Pok\xe9mon.bin\" BINARY")?;
    let found = console.scan()?;
    assert_eq!(found.games.len(), 1);
    assert_eq!(found.refused.len(), 1);
    assert_eq!(found.refused[0].reason, Reason::NotRecognised);
    Ok(())
}

/// Two versions of a disc in archives of the same date, whose tracks have the same sizes.
#[test]
fn a_copy_never_goes_on_with_another_version_of_an_archive() -> TestResult {
    let console = Console::new()?;
    let disc = |one: &'static [u8]| -> [(&str, &[u8]); 3] {
        [
            ("Game.cue", SHEET.as_bytes()),
            ("Game (Track 1).bin", one),
            ("Game (Track 2).bin", TWO),
        ]
    };
    let archive = console.put("a.zip", &zip(&disc(ONE))?)?;
    console.cut_short(SHEET.len() + ONE.len(), Interruption::DriveRemoved)?;
    change_unseen(&archive, &zip(&disc(OTHER))?)?;
    let (report, kept) = console.resume()?;
    assert_eq!(kept, 0);
    assert_eq!(
        report.imported,
        [GameId::of_files(vec![digest(OTHER), digest(TWO)])]
    );
    Ok(())
}

#[test]
fn archives_and_packages_hold_discs() -> TestResult {
    let console = Console::new()?;
    let disc: [(&str, &[u8]); 3] = [
        ("In/Game.cue", SHEET.as_bytes()),
        ("In/game (track 1).BIN", ONE),
        ("In/Game (Track 2).bin", TWO),
    ];
    console.put("disc.zip", &zip(&disc)?)?;
    console.put(
        "lacks.zip",
        &zip(&[("Lacks.cue", b"FILE none.bin BINARY")])?,
    )?;
    let found = console.scan()?;
    assert_eq!(found.refused.len(), 1);
    assert_eq!(found.refused[0].file.entry.as_deref(), Some("Lacks.cue"));
    assert_eq!(found.refused[0].reason, Reason::Damaged);
    assert_eq!(console.import()?.imported, [disc_id()]);
    let dir = console
        .only_game()?
        .reachable_files()?
        .content_dir
        .clone()
        .ok_or("one file")?;
    assert_eq!(
        files_below(&dir)?,
        ["Game (Track 1).bin", "Game (Track 2).bin", "Game.cue"]
    );

    console.library.remove(&disc_id(), |_| {})?;
    fs::remove_file(console.drive.join("disc.zip"))?;
    let manifest = "format = 1\ntitle = \"Ridge\"\nsystem = \"ps1\"\ngame = \"In/Game.cue\"\n";
    let mut package = vec![("hearth.toml", manifest.as_bytes())];
    package.extend(disc);
    console.put("ridge.hearth", &zip(&package)?)?;
    assert_eq!(console.import()?.imported, [disc_id()]);
    assert_eq!(console.only_game()?.title, "Ridge");
    Ok(())
}

#[test]
fn a_copy_cut_short_by_the_drive_goes_on_from_the_files_finished() -> TestResult {
    let mut console = Console::with_disc()?;
    let report = console.cut_short(SHEET.len() + ONE.len(), Interruption::DriveRemoved)?;
    assert_eq!(
        report.end,
        ImportEnd::Interrupted(Interruption::DriveRemoved)
    );
    let finished = [
        "several/content/Game (Track 1).bin",
        "several/content/Game.cue",
    ];
    assert_eq!(console.left()?, finished, "the file cut short is gone");

    console = console.reopen()?;
    console.library.clear_leftovers()?;
    assert_eq!(console.left()?, finished);

    // Read again, it would give another game.
    change_unseen(
        &console.drive.join("Disc/Game (Track 1).bin"),
        &playstation(2),
    )?;
    let (report, kept) = console.resume()?;
    assert_eq!(report.imported, [disc_id()]);
    assert_eq!(kept, (SHEET.len() + ONE.len()) as u64);
    assert_eq!(console.left()?, [""; 0]);

    // Nothing is kept once the game is in the library.
    console.library.remove(&disc_id(), |_| {})?;
    let (_, kept) = console.resume()?;
    assert_eq!(kept, 0);
    Ok(())
}

/// Nothing runs after a power cut: a panic in the middle of the copy stands for it.
#[test]
fn a_copy_cut_short_by_a_crash_goes_on_from_the_last_checkpoint() -> TestResult {
    const LARGE: u64 = 64 << 20;
    let mut console = Console::with_disc()?;
    console.lengthen_track(LARGE)?;
    let games = console.scan()?.games;
    let crash = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        console.library.import(
            &games,
            Place::Console,
            &Interrupt::new(),
            |event| match event {
                ImportEvent::Progress { copied, .. } if copied > LARGE + SHEET.len() as u64 => {
                    panic!("power cut")
                }
                _ => {}
            },
        )
    }));
    assert!(crash.is_err());

    console = console.reopen()?;
    console.library.clear_leftovers()?;
    assert_eq!(
        console.left()?,
        [
            "several/content/Game (Track 1).bin",
            "several/content/Game.cue"
        ]
    );
    let (report, kept) = console.resume()?;
    assert_eq!(kept, LARGE + SHEET.len() as u64);
    assert_eq!(report.imported.len(), 1);
    Ok(())
}

#[test]
fn a_copy_whose_record_is_damaged_reads_that_file_again() -> TestResult {
    let console = Console::with_disc()?;
    console.cut_short(SHEET.len() + ONE.len(), Interruption::DriveRemoved)?;
    let console = console.reopen_after(|database| {
        Connection::open(database)?.execute(
            "UPDATE kept_files SET sha1 = x'00' WHERE path LIKE '%Track 1%'",
            [],
        )?;
        Ok(())
    })?;
    console.library.clear_leftovers()?;
    let (report, kept) = console.resume()?;
    assert_eq!(report.imported, [disc_id()]);
    assert_eq!(kept, SHEET.len() as u64);
    Ok(())
}

#[test]
fn a_disc_outlives_a_damaged_database() -> TestResult {
    let console = Console::with_disc()?;
    console.import()?;
    let disc = console.only_game()?;
    // A column that is not the library's sets the database aside; its rows are read.
    let console = console.reopen_after(|database| {
        Ok(Connection::open(database)?
            .execute_batch("ALTER TABLE plays RENAME COLUMN favourite TO favourit")?)
    })?;
    let aside = fs::read_dir(console.data.join("library"))?
        .filter_map(Result::ok)
        .any(|entry| entry.file_name().to_string_lossy().contains("damaged"));
    assert!(aside);
    assert_eq!(console.only_game()?, disc);

    // Without its row, it waits in place to be imported again.
    let console = console.reopen_after(|database| Ok(fs::remove_file(database)?))?;
    assert!(console.library.games()?.is_empty());
    assert!(disc.reachable_files()?.content.exists());
    assert_eq!(console.import()?.imported, [disc_id()]);
    assert_eq!(
        console.only_game()?.reachable_files()?.content,
        disc.reachable_files()?.content
    );
    Ok(())
}

/// What a console with a full storage can only do without writing.
#[test]
fn a_game_that_does_not_fit_leaves_the_database_alone() -> TestResult {
    let console = Console::with_disc()?;
    let too_large = 1 << 42;
    console.lengthen_track(too_large)?;
    File::create(console.drive.join("large.gba"))?.set_len(too_large)?;
    let database = || {
        ["library.sqlite", "library.sqlite-wal"]
            .map(|name| fs::read(console.data.join("library").join(name)).unwrap_or_default())
    };
    let before = database();
    let report = console.import()?;
    let reasons: Vec<_> = report.not_imported.iter().map(|one| one.reason).collect();
    assert_eq!(reasons, [Reason::NotEnoughSpace; 2]);
    assert!(before == database());
    Ok(())
}

/// As after a crash once the game was moved out, before its record was deleted.
#[test]
fn a_record_whose_copy_is_gone_is_forgotten() -> TestResult {
    let console = Console::with_disc()?;
    console.cut_short(SHEET.len() + ONE.len(), Interruption::DriveRemoved)?;
    fs::remove_dir_all(console.incoming().join("several"))?;
    let console = console.reopen()?;
    console.library.clear_leftovers()?;
    let (report, kept) = console.resume()?;
    assert_eq!(kept, 0);
    assert_eq!(report.imported, [disc_id()]);
    Ok(())
}

#[test]
fn a_copy_of_files_changed_since_starts_over() -> TestResult {
    let console = Console::with_disc()?;
    console.cut_short(SHEET.len() + ONE.len(), Interruption::DriveRemoved)?;
    let track = console.put("Disc/Game (Track 1).bin", OTHER)?;
    File::options()
        .write(true)
        .open(track)?
        .set_modified(SystemTime::now() + Duration::from_secs(60))?;
    let (report, kept) = console.resume()?;
    assert_eq!(kept, 0);
    assert_eq!(
        report.imported,
        [GameId::of_files(vec![digest(OTHER), digest(TWO)])]
    );
    Ok(())
}

#[test]
fn a_copy_the_player_stops_leaves_nothing() -> TestResult {
    let console = Console::with_disc()?;
    let report = console.cut_short(SHEET.len() + ONE.len(), Interruption::Stopped)?;
    assert_eq!(report.end, ImportEnd::Interrupted(Interruption::Stopped));
    assert_eq!(console.left()?, [""; 0]);
    assert_eq!(console.resume()?.1, 0);
    Ok(())
}

#[test]
fn another_game_of_several_files_replaces_the_copy_kept() -> TestResult {
    let console = Console::with_disc()?;
    console.cut_short(SHEET.len() + ONE.len(), Interruption::DriveRemoved)?;
    fs::rename(console.drive.join("Disc"), console.data.join("Disc"))?;
    console.put("b.cue", sheet("b.bin").as_bytes())?;
    console.put("b.bin", OTHER)?;
    let (report, kept) = console.resume()?;
    assert_eq!(report.imported, [GameId::from_digest(digest(OTHER))]);
    assert_eq!(kept, 0);
    let dir = console
        .only_game()?
        .reachable_files()?
        .content_dir
        .clone()
        .ok_or("one file")?;
    assert_eq!(files_below(&dir)?, ["b.bin", "b.cue"]);
    Ok(())
}

#[test]
fn a_game_of_one_file_leaves_the_copy_kept() -> TestResult {
    let console = Console::with_disc()?;
    console.cut_short(SHEET.len() + ONE.len(), Interruption::DriveRemoved)?;
    fs::rename(console.drive.join("Disc"), console.data.join("Disc"))?;
    console.put("a.gba", b"a")?;
    console.import()?;
    fs::remove_file(console.drive.join("a.gba"))?;
    fs::rename(console.data.join("Disc"), console.drive.join("Disc"))?;
    assert_eq!(console.resume()?.1, (SHEET.len() + ONE.len()) as u64);
    Ok(())
}

#[test]
fn leftovers_of_a_crash_wait_for_the_worker() -> TestResult {
    let mut console = Console::with_disc()?;
    console.cut_short(SHEET.len() + ONE.len(), Interruption::DriveRemoved)?;
    for (path, bytes) in [
        ("removed/content/a.bin", b"a".as_slice()),
        ("copy/game.gba", b"b"),
        ("several/content/Game (Track 2).bin", b"the m"),
        ("several/cover.png", b"c"),
    ] {
        let path = console.incoming().join(path);
        fs::create_dir_all(path.parent().ok_or("no parent")?)?;
        fs::write(path, bytes)?;
    }
    console = console.reopen()?;
    assert_eq!(console.left()?.len(), 6, "opening does not wait for them");
    console.library.clear_leftovers()?;
    assert_eq!(
        console.left()?,
        [
            "several/content/Game (Track 1).bin",
            "several/content/Game.cue"
        ]
    );
    assert!(!console.incoming().join("removed").exists());
    assert_eq!(console.resume()?.0.imported, [disc_id()]);
    Ok(())
}

#[test]
fn a_game_whose_files_are_gone_is_removed_at_the_next_opening() -> TestResult {
    let mut console = Console::with_disc()?;
    console.import()?;
    fs::remove_file(&console.only_game()?.reachable_files()?.content)?;
    console = console.reopen()?;
    assert_eq!(console.library.games()?, []);
    Ok(())
}
