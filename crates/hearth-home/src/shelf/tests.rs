use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::{fs, io::Read as _};

use tempfile::TempDir;

use super::*;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x40\0\0\0\x40\x08\x06\0\0\0\0\0\0\0\
                     \0\0\0\0IDAT\0\0\0\0";

struct Home {
    dir: TempDir,
    shelf: Shelf,
    /// The time of the last look.
    now: Instant,
}

impl Home {
    fn with(files: &[(&str, &[u8])]) -> TestResult<Self> {
        let dir = tempfile::tempdir()?;
        for name in ["games", "data"] {
            fs::create_dir(dir.path().join(name))?;
        }
        let shelf = open(dir.path())?;
        let home = Self {
            dir,
            shelf,
            now: Instant::now(),
        };
        for (path, bytes) in files {
            home.put(path, bytes)?;
        }
        Ok(home)
    }

    fn path(&self, path: &str) -> PathBuf {
        self.dir.path().join("games").join(path)
    }

    fn put(&self, path: &str, bytes: &[u8]) -> TestResult {
        let path = self.path(path);
        fs::create_dir_all(path.parent().ok_or("no parent")?)?;
        Ok(fs::write(path, bytes)?)
    }

    fn restart(&mut self) -> TestResult {
        self.shelf = open(self.dir.path())?;
        Ok(())
    }

    /// Looks `later` than the last time.
    fn look(&mut self, later: Duration) -> TestResult<Look> {
        self.now += later;
        let look = self.shelf.look_at(self.now, READ_FOR, &Interrupt::new())?;
        Ok(look.ok_or("interrupted")?)
    }

    /// Looks until what is there now is offered.
    fn settle(&mut self) -> TestResult<Arc<List>> {
        self.look(Duration::ZERO)?;
        let look = self.look(SETTLED_AFTER)?;
        assert_eq!(look.next, LOOK_EVERY);
        Ok(look.list)
    }

    fn read(&self, game: &Game, path: &str, offset: u64) -> Result<Vec<u8>, OpenError> {
        let mut bytes = Vec::new();
        self.shelf
            .open_file(&game.id(), &game.version(), path, offset)?
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

fn open(dir: &Path) -> Result<Shelf, Error> {
    Shelf::open(
        &dir.join("games"),
        &dir.join("data"),
        &dir.join("disc-reader"),
    )
}

fn titles(list: &List) -> Vec<&str> {
    list.games().iter().map(Game::title).collect()
}

fn id(bytes: &[u8]) -> GameId {
    GameId::from_digest(*Digest::of(bytes).as_bytes())
}

fn sheet(track: &str) -> Vec<u8> {
    format!("FILE \"{track}\" BINARY\n  TRACK 01 MODE1/2048\n    INDEX 01 00:00:00\n").into_bytes()
}

/// The data of a PlayStation disc, another one for each `number`.
fn disc(number: u8) -> Vec<u8> {
    const SECTOR: usize = 2048;
    let start = b"BOOT = cdrom:\\SLUS_000.01;1\r\n";
    let record = |name: &[u8], sector: u32, size: usize| {
        let mut record = vec![0; 33];
        record[2..6].copy_from_slice(&sector.to_le_bytes());
        record[10..14].copy_from_slice(&(size as u32).to_le_bytes());
        record[32] = name.len() as u8;
        record.extend(name);
        record.resize(record.len().next_multiple_of(2), 0);
        record[0] = record.len() as u8;
        record
    };
    let mut disc = vec![0; 19 * SECTOR];
    let mut put = |at: usize, bytes: &[u8]| disc[at..][..bytes.len()].copy_from_slice(bytes);
    put(16 * SECTOR, b"\x01CD001\x01");
    put(16 * SECTOR + 8, format!("{:32}", "PLAYSTATION").as_bytes());
    put(16 * SECTOR + 156, &record(b"\0", 17, SECTOR));
    let folder = [
        record(b"\0", 17, SECTOR),
        record(b"\x01", 17, SECTOR),
        record(b"SYSTEM.CNF;1", 18, start.len()),
    ];
    put(17 * SECTOR, &folder.concat());
    put(18 * SECTOR, start);
    disc.push(number);
    disc
}

/// The least of a Windows program with windows.
fn program() -> Vec<u8> {
    let mut bytes = vec![0; 0x100];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[0x3c] = 0x40;
    bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
    bytes[0x44..0x46].copy_from_slice(&0x8664u16.to_le_bytes());
    bytes[0x40 + 92] = 2;
    bytes
}

/// What the only entry of an archive of [`zip`] holds, and its CRC-32.
const ENTRY: &[u8] = b"123456789";
const ENTRY_CRC: u32 = 0xcbf4_3926;

/// A ZIP archive with one file, stored as it is.
fn zip(name: &str) -> Vec<u8> {
    let mut common = vec![20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0];
    common.extend(ENTRY_CRC.to_le_bytes());
    for size in [ENTRY.len(), ENTRY.len(), name.len()] {
        common.extend((size as u32).to_le_bytes());
    }
    let mut archive = b"PK\x03\x04".to_vec();
    archive.extend(&common);
    archive.extend(name.as_bytes());
    archive.extend(ENTRY);
    let directory = archive.len() as u32;
    archive.extend(b"PK\x01\x02\x14\0");
    archive.extend(&common);
    archive.extend([0; 14]);
    archive.extend(name.as_bytes());
    let size = archive.len() as u32 - directory;
    archive.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    archive.extend(size.to_le_bytes());
    archive.extend(directory.to_le_bytes());
    archive.extend([0; 2]);
    archive
}

#[test]
fn games_are_offered_when_their_digests_cannot_be_saved() -> TestResult {
    let mut home = Home::with(&[("a.gba", b"a"), ("b.gba", b"b")])?;
    let db = rusqlite::Connection::open(home.dir.path().join("data/shelf.db"))?;
    db.execute_batch(
        "CREATE TRIGGER full BEFORE INSERT ON digests BEGIN SELECT RAISE(FAIL, 'full'); END",
    )?;
    assert_eq!(titles(&*home.settle()?), ["a", "b"]);

    // They are not read again: this look has no time to.
    let look = home
        .shelf
        .look_at(home.now, Duration::ZERO, &Interrupt::new())?
        .ok_or("interrupted")?;
    assert_eq!(titles(&look.list), ["a", "b"]);

    db.execute_batch("DROP TRIGGER full")?;
    home.put("a.gba", b"another")?;
    home.settle()?;
    let saved: u32 = db.query_row("SELECT count(*) FROM digests", [], |row| row.get(0))?;
    assert_eq!(saved, 1);
    Ok(())
}

#[test]
fn every_kind_of_game_is_offered_with_its_files() -> TestResult {
    let mut home = Home::with(&[
        ("gba/Cartridge.gba", b"cartridge"),
        ("gba/Cartridge.png", PNG),
        ("Pack.zip", &zip("Archive.gba")),
        ("ps1/Disc.cue", &sheet("track.bin")),
        ("ps1/track.bin", &disc(1)),
        ("ps1/set/List.m3u", b"1/a.cue\n2/b.cue\n"),
        ("ps1/set/1/a.cue", &sheet("a.bin")),
        ("ps1/set/1/a.bin", &disc(2)),
        ("ps1/set/2/b.cue", &sheet("b.bin")),
        ("ps1/set/2/b.bin", &disc(3)),
        ("pc/Quest/Quest.exe", &program()),
        ("pc/Quest/data/levels", b"levels"),
        ("notes.txt", b"no game"),
    ])?;
    let list = home.settle()?;
    let files = |game: &Game| -> Vec<String> {
        let entries = game.contents().entries();
        entries.map(|(path, _)| path.to_owned()).collect()
    };
    let found: Vec<_> = list
        .games()
        .iter()
        .map(|game| (game.title(), game.system().as_str(), files(game)))
        .collect();
    let expected: [(&str, &str, &[&str]); 5] = [
        ("Archive", "gba", &["Pack.zip"]),
        ("Cartridge", "gba", &["Cartridge.gba", "Cartridge.png"]),
        ("Disc", "ps1", &["Disc.cue", "track.bin"]),
        (
            "List",
            "ps1",
            &[
                "1", "1/a.bin", "1/a.cue", "2", "2/b.bin", "2/b.cue", "List.m3u",
            ],
        ),
        (
            "Quest",
            "pc",
            &[
                "Quest",
                "Quest/Quest.exe",
                "Quest/data",
                "Quest/data/levels",
            ],
        ),
    ];
    assert_eq!(found.len(), expected.len(), "{found:?}");
    for ((title, system, files), expected) in found.iter().zip(expected) {
        assert_eq!((*title, *system), (expected.0, expected.1));
        assert_eq!(*files, expected.2);
    }

    let [archive, cartridge, _, list_of_discs, _] = list.games() else {
        return Err("not five games".into());
    };
    assert_eq!(archive.id(), id(ENTRY));
    assert_eq!(archive.size(), 9);
    assert_eq!(archive.contents().size(), zip("Archive.gba").len() as u64);
    assert_eq!(cartridge.id(), id(b"cartridge"));
    assert_eq!(cartridge.version(), cartridge.contents().digest());
    let day = Duration::from_secs(24 * 60 * 60);
    assert!(cartridge.added().elapsed()? < day);
    let of_set = |number| *Digest::of(&disc(number)).as_bytes();
    assert_eq!(
        list_of_discs.id(),
        GameId::of_files(vec![of_set(2), of_set(3)])
    );
    Ok(())
}

#[test]
fn a_file_is_read_from_where_it_is_asked_for() -> TestResult {
    let mut home = Home::with(&[("a/Game.gba", b"content"), ("a/Game.png", PNG)])?;
    let list = home.settle()?;
    let game = &list.games()[0];
    assert_eq!(home.read(game, "Game.gba", 0)?, b"content");
    assert_eq!(home.read(game, "Game.gba", 3)?, b"tent");
    let cover = home.shelf.cover(&game.id(), &game.version())?;
    assert_eq!(cover.as_deref(), Some(PNG));
    for path in ["a/Game.gba", "../a/Game.gba", "Other.gba", ""] {
        let read = home.read(game, path, 0);
        assert!(matches!(read, Err(OpenError::Changed)), "{path}");
    }
    Ok(())
}

#[test]
fn a_change_makes_another_version_and_the_old_one_is_not_given() -> TestResult {
    let mut home = Home::with(&[("Game.gba", b"one"), ("Other.gba", b"other")])?;
    let before = home.settle()?;
    let number = home.look(LOOK_EVERY)?.list.number();
    assert_eq!(number, before.number());

    home.put("Game.gba", b"two")?;
    let old = &before.games()[0];
    let read = home.read(old, "Game.gba", 0);
    assert!(matches!(read, Err(OpenError::Changed)));
    let look = home.look(LOOK_EVERY)?;
    assert_eq!(titles(&look.list), ["Other"]);
    assert_ne!(look.list.number(), number);
    assert_eq!(look.next, SETTLED_AFTER);

    let after = home.look(SETTLED_AFTER)?.list;
    let new = &after.games()[0];
    assert_eq!((new.title(), new.id()), ("Game", id(b"two")));
    assert_ne!(new.version(), old.version());
    fs::remove_file(home.path("Game.gba"))?;
    let read = home.read(new, "Game.gba", 0);
    assert!(matches!(read, Err(OpenError::Changed)));
    Ok(())
}

#[test]
fn a_game_being_copied_waits_until_it_is_whole() -> TestResult {
    let mut home = Home::with(&[("pc/Quest/Quest.exe", &program())])?;
    let mut contents = b"levels".to_vec();
    for _ in 0..3 {
        // One file grows, then another comes.
        contents.push(0);
        home.put("pc/Quest/levels", &contents)?;
        let look = home.look(SETTLED_AFTER)?;
        assert_eq!(titles(&look.list), [""; 0]);
        assert_eq!(look.next, SETTLED_AFTER);
    }
    home.put("pc/Quest/music", b"music")?;
    assert_eq!(titles(&home.look(SETTLED_AFTER)?.list), [""; 0]);
    let too_soon = home.look(SETTLED_AFTER / 2)?;
    assert_eq!(titles(&too_soon.list), [""; 0]);
    let list = home.look(SETTLED_AFTER)?.list;
    assert_eq!(titles(&list), ["Quest"]);
    assert_eq!(list.games()[0].contents().files().len(), 3);
    Ok(())
}

#[test]
fn a_copy_that_keeps_the_date_and_the_size_is_seen() -> TestResult {
    let mut home = Home::with(&[("Game.gba", b"one")])?;
    home.settle()?;
    let date = fs::metadata(home.path("Game.gba"))?.modified()?;
    home.put("new", b"two")?;
    File::options()
        .write(true)
        .open(home.path("new"))?
        .set_modified(date)?;
    fs::rename(home.path("new"), home.path("Game.gba"))?;
    let list = home.settle()?;
    assert_eq!(list.games()[0].id(), id(b"two"));
    Ok(())
}

#[test]
fn a_link_is_neither_offered_nor_followed() -> TestResult {
    let mut home = Home::with(&[("a/Game.gba", b"game")])?;
    let outside = home.dir.path().join("outside");
    fs::create_dir(&outside)?;
    fs::write(outside.join("Game.gba"), b"game")?;
    fs::write(outside.join("Secret.gba"), b"secret")?;
    symlink(outside.join("Secret.gba"), home.path("Secret.gba"))?;
    symlink(&outside, home.path("folder"))?;
    let list = home.settle()?;
    assert_eq!(titles(&list), ["Game"]);

    fs::rename(home.path("a"), home.dir.path().join("moved"))?;
    symlink(&outside, home.path("a"))?;
    let read = home.read(&list.games()[0], "Game.gba", 0);
    assert!(matches!(read, Err(OpenError::Unreadable(_))), "{read:?}");
    Ok(())
}

/// Changes what the cache says of the files, to see whether it is used.
fn forge(home: &Home) -> TestResult {
    let db = rusqlite::Connection::open(home.dir.path().join("data/shelf.db"))?;
    let forged = Digest::of(b"forged");
    db.execute("UPDATE digests SET sha256 = ?1", [forged.as_bytes()])?;
    Ok(())
}

#[test]
fn a_file_read_before_is_not_read_again() -> TestResult {
    let mut home = Home::with(&[("Game.gba", b"one"), ("Pack.zip", &zip("Zipped.gba"))])?;
    let before = home.settle()?;
    home.restart()?;
    assert_eq!(titles(&home.shelf.list()), [""; 0]);
    let look = home.look(Duration::ZERO)?;
    assert_eq!(titles(&look.list), ["Game", "Zipped"], "without waiting");
    assert_eq!(look.list.number(), before.number());

    forge(&home)?;
    let list = home.look(LOOK_EVERY)?.list;
    assert_eq!(list.games()[0].id(), id(b"forged"));
    assert_eq!(list.games().len(), 1, "one id is offered once");
    home.put("Game.gba", b"new")?;
    let list = home.settle()?;
    assert_eq!(list.games()[0].id(), id(b"new"));
    Ok(())
}

#[test]
fn a_cache_that_is_lost_or_damaged_is_made_again() -> TestResult {
    let mut home = Home::with(&[("Game.gba", b"one")])?;
    let number = home.settle()?.number();
    fs::write(home.dir.path().join("data/shelf.db"), b"not a database")?;
    home.restart()?;
    assert_eq!(home.settle()?.number(), number);
    Ok(())
}

#[test]
fn a_look_gives_what_it_has_and_goes_on_the_next_time() -> TestResult {
    let mut home = Home::with(&[("Game.gba", b"one")])?;
    home.settle()?;
    home.put("Other.gba", b"two")?;
    home.look(Duration::ZERO)?;
    home.now += SETTLED_AFTER;
    let look = home
        .shelf
        .look_at(home.now, Duration::ZERO, &Interrupt::new())?
        .ok_or("interrupted")?;
    assert_eq!(titles(&look.list), ["Game"]);
    assert_eq!(look.next, Duration::ZERO);
    let look = home.look(look.next)?;
    assert_eq!(titles(&look.list), ["Game", "Other"]);
    Ok(())
}

#[test]
fn a_look_that_ends_early_keeps_the_list() -> TestResult {
    let mut home = Home::with(&[("Game.gba", b"one")])?;
    home.settle()?;
    let interrupt = Interrupt::new();
    interrupt.stop();
    assert!(home.shelf.look(&interrupt)?.is_none());
    fs::remove_dir_all(home.path(""))?;
    assert!(matches!(
        home.look(LOOK_EVERY),
        Err(error) if error.is::<Error>()
    ));
    assert_eq!(titles(&home.shelf.list()), ["Game"]);
    Ok(())
}

#[test]
fn a_damaged_archive_is_read_once() -> TestResult {
    let mut archive = zip("Zipped.gba");
    let content = archive.windows(ENTRY.len()).position(|part| part == ENTRY);
    archive[content.ok_or("no entry")?] = b'0';
    let mut home = Home::with(&[("Pack.zip", &archive)])?;
    assert_eq!(titles(&*home.settle()?), [""; 0]);
    let db = rusqlite::Connection::open(home.dir.path().join("data/shelf.db"))?;
    let damaged: i64 = db.query_row(
        "SELECT COUNT(*) FROM digests WHERE sha256 IS NULL AND entry = 0",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(damaged, 1);
    Ok(())
}

#[test]
fn the_reader_of_discs_is_told_its_role() -> TestResult {
    let mut home = Home::with(&[("Disc.chd", b"a disc")])?;
    let reader = home.dir.path().join("disc-reader");
    fs::write(&reader, "#!/bin/sh\n[ \"$*\" = read-disc ] && printf ps1\n")?;
    fs::set_permissions(&reader, fs::Permissions::from_mode(0o755))?;
    let list = home.settle()?;
    assert_eq!(list.games()[0].system(), SystemId::Ps1);
    Ok(())
}
