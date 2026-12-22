//! The library against real files: a drive is a directory, the console's storage another.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use hearth_games::{GameId, ProfileId, SystemId};
use hearth_library::{
    Candidate, DriveContents, ImportEnd, ImportEvent, ImportReport, Interrupt, Interruption,
    Library, Play, Reason,
};
use sha1::{Digest, Sha1};
use tempfile::TempDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SYSTEMS: &[SystemId] = &[SystemId::Gba, SystemId::Nes, SystemId::Snes, SystemId::Md];

/// The headers of a 64 by 64 PNG image, all the library reads of a cover.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x40\0\0\0\x40\x08\x06\0\0\0\0\0\0\0\
                     \0\0\0\0IDAT\0\0\0\0";

struct Console {
    _dir: TempDir,
    drive: PathBuf,
    data: PathBuf,
    library_root: PathBuf,
    catalog: PathBuf,
    library: Library,
    player: ProfileId,
}

impl Console {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let drive = dir.path().join("drive");
        let data = dir.path().join("var/lib/hearth");
        let catalog = dir.path().join("usr/share/hearth/catalog");
        fs::create_dir_all(&drive)?;
        fs::create_dir_all(&catalog)?;
        let library = Library::open(&data, &catalog)?;
        let player = library.create_profile("cat")?.id;
        Ok(Self {
            _dir: dir,
            drive,
            library_root: data.join("library"),
            data,
            catalog,
            library,
            player,
        })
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

    fn import(&self, games: &[Candidate]) -> ImportReport {
        self.library.import(games, &Interrupt::new(), |_| {})
    }

    fn import_all(&self) -> Result<ImportReport, Box<dyn std::error::Error>> {
        let contents = self.scan()?;
        let mut report = self.import(&contents.games);
        let mut refused = contents.refused;
        refused.append(&mut report.not_imported);
        report.not_imported = refused;
        Ok(report)
    }

    fn reopen(&mut self) -> Result<(), hearth_library::Error> {
        self.library = Library::open(&self.data, &self.catalog)?;
        Ok(())
    }

    fn titles(&self) -> Result<Vec<String>, hearth_library::Error> {
        let mut titles: Vec<_> = self
            .library
            .games()?
            .into_iter()
            .map(|game| game.title)
            .collect();
        titles.sort();
        Ok(titles)
    }

    fn incoming_is_empty(&self) -> Result<bool, std::io::Error> {
        Ok(fs::read_dir(self.library_root.join("incoming"))?
            .next()
            .is_none())
    }
}

fn id_of(bytes: &[u8]) -> GameId {
    use sha2::Digest as _;
    GameId::from_digest(sha2::Sha256::digest(bytes).into())
}

fn dat_entry(name: &str, bytes: &[u8]) -> String {
    let sha1: String = Sha1::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect();
    format!(
        "game (\n\tname \"{name}\"\n\trom ( name \"{name}.sfc\" size {} sha1 {sha1} )\n)\n",
        bytes.len()
    )
}

fn zip(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, zip::result::ZipError> {
    zip_with(CompressionMethod::Deflated, entries)
}

fn zip_with(
    method: CompressionMethod,
    entries: &[(&str, &[u8])],
) -> Result<Vec<u8>, zip::result::ZipError> {
    let options = SimpleFileOptions::default().compression_method(method);
    let mut writer = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        writer.start_file(*name, options)?;
        writer.write_all(bytes)?;
    }
    Ok(writer.finish()?.into_inner())
}

fn package(manifest: &str, game: (&str, &[u8]), cover: Option<(&str, &[u8])>) -> Vec<u8> {
    let mut entries = vec![("hearth.toml", manifest.as_bytes()), game];
    entries.extend(cover);
    zip(&entries).unwrap_or_default()
}

const MANIFEST: &str = "format = 1\ntitle = \"Chrono Quest\"\nsystem = \"snes\"\ngame = \"rom/cq.sfc\"\ncover = \"cover.png\"\n";

#[test]
fn scan_finds_games_anywhere_and_lists_them_by_title() -> TestResult {
    let console = Console::new()?;
    console.put("Super Mario World (USA).sfc", b"smw")?;
    console.put("deep/a/b/advance_wars.GBA", b"aw")?;
    console.put("copy/Super Mario World (USA).sfc", b"smw")?;
    console.put("._Super Mario World (USA).sfc", b"apple double")?;
    console.put(".hidden/game.nes", b"hidden")?;
    console.put("notes.txt", b"not a game")?;
    console.put("game.bin", b"ambiguous")?;
    console.put("cd.chd", b"no engine")?;

    let mut checked = 0;
    let contents = console
        .library
        .scan(
            std::slice::from_ref(&console.drive),
            SYSTEMS,
            &Interrupt::new(),
            |n| checked = n,
        )?
        .ok_or("interrupted")?;
    let titles: Vec<_> = contents.games.iter().map(Candidate::title).collect();
    assert_eq!(titles, ["advance wars", "Super Mario World"]);
    assert_eq!(checked, 3);
    assert!(contents.refused.is_empty());
    assert!(contents.games.iter().all(|game| !game.already_on_console()));
    Ok(())
}

#[test]
fn scan_of_a_missing_drive_fails() -> TestResult {
    let console = Console::new()?;
    assert!(
        console
            .library
            .scan(
                &[console.drive.join("absent")],
                SYSTEMS,
                &Interrupt::new(),
                |_| {}
            )
            .is_err()
    );
    Ok(())
}

#[test]
fn every_file_system_of_a_drive_is_searched() -> TestResult {
    let console = Console::new()?;
    console.put("first/a.gba", b"a")?;
    console.put("second/b.gba", b"b")?;
    let mounts = ["first", "absent", "second"].map(|mount| console.drive.join(mount));
    let contents = console
        .library
        .scan(&mounts, SYSTEMS, &Interrupt::new(), |_| {})?
        .ok_or("scan interrupted")?;
    let titles: Vec<_> = contents.games.iter().map(Candidate::title).collect();
    assert_eq!(titles, ["a", "b"]);
    Ok(())
}

#[test]
fn a_failure_of_the_storage_ends_the_import() -> TestResult {
    let console = Console::new()?;
    for name in ["a", "b", "c"] {
        console.put(&format!("{name}.gba"), name.as_bytes())?;
    }
    let contents = console.scan()?;
    let incoming = console.library_root.join("incoming");
    let report = console
        .library
        .import(&contents.games, &Interrupt::new(), |event| {
            if let ImportEvent::Copying { index: 1, .. } = event {
                // A file in its place refuses the staging directory.
                let replaced =
                    fs::remove_dir_all(&incoming).and_then(|()| fs::write(&incoming, b""));
                assert!(replaced.is_ok(), "{replaced:?}");
            }
        });
    assert_eq!(report.end, ImportEnd::Completed);
    assert_eq!(report.imported, [id_of(b"a")]);
    let left: Vec<_> = report
        .not_imported
        .iter()
        .map(|left| (left.file.file.as_str(), left.reason))
        .collect();
    assert_eq!(
        left,
        [("b.gba", Reason::NotCopied), ("c.gba", Reason::NotCopied)]
    );
    Ok(())
}

#[test]
fn scan_offers_only_the_systems_given() -> TestResult {
    let console = Console::new()?;
    console.put("a.gba", b"a")?;
    console.put("b.nes", b"b")?;
    let contents = console
        .library
        .scan(
            std::slice::from_ref(&console.drive),
            &[SystemId::Nes],
            &Interrupt::new(),
            |_| {},
        )?
        .ok_or("interrupted")?;
    assert_eq!(contents.games.len(), 1);
    assert_eq!(contents.games[0].title(), "b");
    Ok(())
}

#[test]
fn import_copies_games_and_names_them_from_the_catalog() -> TestResult {
    let console = Console::new()?;
    let zelda = b"zelda rom".as_slice();
    fs::write(
        console.catalog.join("snes.dat"),
        format!(
            "clrmamepro ( name \"test\" )\n{}",
            dat_entry("Legend of Zelda, The - A Link to the Past (USA)", zelda)
        ),
    )?;
    console.put("z.sfc", zelda)?;
    console.put("Metroid Fusion (Europe).gba", b"metroid")?;

    let contents = console.scan()?;
    let mut events = Vec::new();
    let report = console
        .library
        .import(&contents.games, &Interrupt::new(), |event| {
            events.push(match event {
                ImportEvent::Copying { index, .. } => format!("copying {index}"),
                ImportEvent::Progress { copied, total, .. } => format!("{copied}/{total}"),
                ImportEvent::Imported(game) => format!("imported {}", game.id),
            });
        });
    assert_eq!(report.end, ImportEnd::Completed);
    assert_eq!(report.imported.len(), 2);
    assert_eq!(
        events,
        [
            "copying 0",
            "7/16",
            &format!("imported {}", id_of(b"metroid")),
            "copying 1",
            "16/16",
            &format!("imported {}", id_of(zelda)),
        ]
    );
    assert_eq!(
        console.titles()?,
        ["Metroid Fusion", "The Legend of Zelda - A Link to the Past"]
    );

    let game = console
        .library
        .game(&id_of(zelda))?
        .ok_or("zelda not installed")?;
    assert_eq!(game.system, SystemId::Snes);
    assert_eq!(fs::read(&game.content)?, zelda);
    assert_eq!(
        game.content.extension().and_then(|e| e.to_str()),
        Some("sfc")
    );
    assert_eq!(game.cover, None);
    assert_eq!(game.size, zelda.len() as u64);
    assert!(console.incoming_is_empty()?);
    Ok(())
}

#[test]
fn games_already_on_the_console_are_marked_then_discarded_by_id() -> TestResult {
    let console = Console::new()?;
    console.put("Advance Wars.gba", b"aw")?;
    console.import_all()?;

    console.put("Another Name.gba", b"aw")?;
    console.put("New.gba", b"new")?;
    let contents = console.scan()?;
    let listed: Vec<_> = contents
        .games
        .iter()
        .map(|game| (game.title(), game.already_on_console()))
        .collect();
    assert_eq!(
        listed,
        [
            ("Another Name", false),
            ("New", false),
            ("Advance Wars", true)
        ]
    );
    assert_eq!(contents.new_games().count(), 2);

    let report = console.import(&contents.games);
    assert_eq!(report.imported, [id_of(b"new")]);
    assert_eq!(report.already_on_console, 2);
    assert_eq!(console.titles()?, ["Advance Wars", "New"]);
    assert!(
        console
            .scan()?
            .games
            .iter()
            .all(Candidate::already_on_console)
    );
    Ok(())
}

#[test]
fn zip_archives_contribute_each_game_they_hold() -> TestResult {
    let console = Console::new()?;
    console.put(
        "collection.zip",
        &zip(&[
            ("Sonic (Europe).md", b"sonic"),
            ("docs/readme.txt", b"text"),
            ("sub/Streets.gen", b"streets"),
        ])?,
    )?;
    console.put("empty.zip", &zip(&[("readme.txt", b"text")])?)?;
    console.put("broken.zip", b"PK not really")?;

    let report = console.import_all()?;
    assert_eq!(report.end, ImportEnd::Completed);
    assert!(report.not_imported.is_empty());
    assert_eq!(console.titles()?, ["Sonic", "Streets"]);
    let sonic = console.library.game(&id_of(b"sonic"))?.ok_or("sonic")?;
    assert_eq!(sonic.system, SystemId::Md);
    assert_eq!(fs::read(sonic.content)?, b"sonic");
    Ok(())
}

#[test]
fn a_package_brings_its_title_and_cover() -> TestResult {
    let console = Console::new()?;
    console.put(
        "cq.hearth",
        &package(MANIFEST, ("rom/cq.sfc", b"cq"), Some(("cover.png", PNG))),
    )?;
    // A package keeps its title even when the catalog knows the game.
    fs::write(
        console.catalog.join("snes.dat"),
        dat_entry("Other (USA)", b"cq"),
    )?;

    let contents = console.scan()?;
    assert_eq!(contents.games[0].title(), "Chrono Quest");
    let report = console.import(&contents.games);
    assert_eq!(report.imported.len(), 1);
    let game = console.library.game(&id_of(b"cq"))?.ok_or("cq")?;
    assert_eq!(game.title, "Chrono Quest");
    assert_eq!(fs::read(game.cover.ok_or("cover")?)?, PNG);
    assert_eq!(fs::read(game.content)?, b"cq");
    Ok(())
}

/// The headers of a square PNG image of `side` pixels.
fn png(side: u32) -> Vec<u8> {
    let mut bytes = PNG.to_vec();
    bytes[16..20].copy_from_slice(&side.to_be_bytes());
    bytes[20..24].copy_from_slice(&side.to_be_bytes());
    bytes
}

/// The headers of a 64 by 48 baseline JPEG image.
const JPEG: &[u8] =
    b"\xff\xd8\xff\xe0\0\x04\0\0\xff\xc0\0\x0b\x08\0\x30\0\x40\x01\x01\x11\0\xff\xd9";

#[test]
fn images_beside_games_on_the_drive_are_their_covers() -> TestResult {
    let console = Console::new()?;
    console.put("roms/Zelda (USA).sfc", b"zelda")?;
    console.put("roms/zelda (usa).PNG", PNG)?;
    console.put("Metroid.gba", b"metroid")?;
    console.put("Metroid.jpg", JPEG)?;
    console.put("Metroid.txt", b"notes")?;
    console.put("Plain.gba", b"plain")?;
    console.put("roms/Plain.png", PNG)?;
    console.put("Huge.nes", b"huge")?;
    console.put("Huge.png", &png(4097))?;

    let contents = console.scan()?;
    let covers: Vec<_> = contents
        .games
        .iter()
        .map(|game| (game.title(), game.read_cover()))
        .collect();
    assert_eq!(
        covers,
        [
            ("Huge", None),
            ("Metroid", Some(JPEG.to_vec())),
            ("Plain", None),
            ("Zelda", Some(PNG.to_vec())),
        ]
    );

    let report = console.import(&contents.games);
    assert_eq!(report.imported.len(), 4);
    let cover = |rom: &[u8]| -> Result<Option<Vec<u8>>, Box<dyn std::error::Error>> {
        let game = console.library.game(&id_of(rom))?.ok_or("not installed")?;
        Ok(game.cover.map(fs::read).transpose()?)
    };
    assert_eq!(cover(b"zelda")?, Some(PNG.to_vec()));
    assert_eq!(cover(b"metroid")?, Some(JPEG.to_vec()));
    assert_eq!(cover(b"plain")?, None);
    assert_eq!(cover(b"huge")?, None);
    Ok(())
}

#[test]
fn images_in_zip_archives_and_beside_them_are_covers() -> TestResult {
    let console = Console::new()?;
    let big = png(128);
    console.put(
        "collection.zip",
        &zip(&[
            ("Sonic (Europe).md", b"sonic"),
            ("sonic (europe).png", PNG),
            ("sub/Streets.gen", b"streets"),
            ("Streets.png", PNG),
        ])?,
    )?;
    console.put("collection.png", &big)?;
    console.put("Ecco.zip", &zip(&[("rom/Ecco (USA).md", b"ecco")])?)?;
    console.put("ecco.jpeg", JPEG)?;

    let contents = console.scan()?;
    let covers: Vec<_> = contents
        .games
        .iter()
        .map(|game| (game.title(), game.read_cover()))
        .collect();
    assert_eq!(
        covers,
        [
            ("Ecco", Some(JPEG.to_vec())),
            ("Sonic", Some(PNG.to_vec())),
            ("Streets", None),
        ]
    );
    let report = console.import(&contents.games);
    assert_eq!(report.imported.len(), 3);
    let sonic = console.library.game(&id_of(b"sonic"))?.ok_or("sonic")?;
    assert_eq!(fs::read(sonic.cover.ok_or("cover")?)?, PNG);
    let ecco = console.library.game(&id_of(b"ecco"))?.ok_or("ecco")?;
    assert_eq!(fs::read(ecco.cover.ok_or("cover")?)?, JPEG);
    Ok(())
}

#[test]
fn an_image_that_cannot_be_used_leaves_the_game_without_a_cover() -> TestResult {
    let console = Console::new()?;
    console.put(
        "pair.zip",
        &zip(&[
            ("Sonic.md", b"sonic"),
            ("Sonic.png", b"not an image"),
            ("Streets.gen", b"streets"),
        ])?,
    )?;
    console.put("pair.png", PNG)?;
    console.put("Metroid.gba", b"metroid")?;
    let image = console.put("Metroid.png", PNG)?;

    let contents = console.scan()?;
    assert!(
        contents
            .games
            .iter()
            .all(|game| game.title() == "Metroid" || game.read_cover().is_none())
    );
    fs::remove_file(image)?;
    let report = console.import(&contents.games);
    assert_eq!(report.imported.len(), 3);
    for rom in [b"sonic".as_slice(), b"streets", b"metroid"] {
        let game = console.library.game(&id_of(rom))?.ok_or("not installed")?;
        assert_eq!(game.cover, None);
    }
    Ok(())
}

#[test]
fn of_two_copies_of_a_game_the_one_with_an_image_is_listed() -> TestResult {
    for folder in ["a", "z"] {
        let console = Console::new()?;
        console.put("a/Zelda.sfc", b"zelda")?;
        console.put("z/Zelda.sfc", b"zelda")?;
        console.put(&format!("{folder}/Zelda.png"), PNG)?;
        let contents = console.scan()?;
        assert_eq!(contents.games.len(), 1);
        assert_eq!(contents.games[0].read_cover(), Some(PNG.to_vec()));
    }
    Ok(())
}

#[test]
fn a_package_cover_wins_over_the_image_beside_it() -> TestResult {
    let console = Console::new()?;
    let beside = png(256);
    console.put(
        "cq.hearth",
        &package(MANIFEST, ("rom/cq.sfc", b"cq"), Some(("cover.png", PNG))),
    )?;
    console.put("cq.png", &beside)?;
    let bare = MANIFEST
        .replace("cover = \"cover.png\"\n", "")
        .replace("Chrono Quest", "Bare");
    console.put(
        "bare.hearth",
        &package(&bare, ("rom/cq.sfc", b"bare"), None),
    )?;
    console.put("bare.png", &beside)?;

    let contents = console.scan()?;
    assert_eq!(contents.games[0].title(), "Bare");
    assert_eq!(contents.games[0].read_cover(), Some(beside.clone()));
    assert_eq!(contents.games[1].read_cover(), Some(PNG.to_vec()));
    console.import(&contents.games);
    let cq = console.library.game(&id_of(b"cq"))?.ok_or("cq")?;
    assert_eq!(fs::read(cq.cover.ok_or("cover")?)?, PNG);
    let bare = console.library.game(&id_of(b"bare"))?.ok_or("bare")?;
    assert_eq!(fs::read(bare.cover.ok_or("cover")?)?, beside);
    Ok(())
}

#[test]
fn an_animated_package_cover_is_damaged() -> TestResult {
    let console = Console::new()?;
    let mut animated = PNG[..33].to_vec();
    animated.extend(b"\0\0\0\x08acTL\0\0\0\x02\0\0\0\0\0\0\0\0");
    animated.extend(&PNG[33..]);
    console.put(
        "cq.hearth",
        &package(
            MANIFEST,
            ("rom/cq.sfc", b"cq"),
            Some(("cover.png", &animated)),
        ),
    )?;
    let report = console.import_all()?;
    assert_eq!(report.not_imported.len(), 1);
    assert_eq!(report.not_imported[0].reason, Reason::Damaged);
    Ok(())
}

#[test]
fn a_package_renamed_to_zip_is_still_a_package() -> TestResult {
    let console = Console::new()?;
    console.put(
        "cq.zip",
        &package(MANIFEST, ("rom/cq.sfc", b"cq"), Some(("cover.png", PNG))),
    )?;
    console.import_all()?;
    assert_eq!(console.titles()?, ["Chrono Quest"]);
    Ok(())
}

#[test]
fn packages_that_cannot_be_imported_say_why() -> TestResult {
    let console = Console::new()?;
    let game = ("rom/cq.sfc", b"cq".as_slice());
    let cover = Some(("cover.png", PNG));
    console.put(
        "newer.hearth",
        &package(&MANIFEST.replace("format = 1", "format = 2"), game, cover),
    )?;
    console.put(
        "ps1.hearth",
        &package(&MANIFEST.replace("\"snes\"", "\"ps1\""), game, cover),
    )?;
    console.put(
        "unknown.hearth",
        &package(&MANIFEST.replace("\"snes\"", "\"n64\""), game, cover),
    )?;
    console.put(
        "extra.hearth",
        &package(&format!("{MANIFEST}year = 1995\n"), game, cover),
    )?;
    console.put(
        "no-game.hearth",
        &package(MANIFEST, ("rom/other.sfc", b"cq"), cover),
    )?;
    console.put(
        "wrong-ext.hearth",
        &package(
            &MANIFEST.replace("cq.sfc", "cq.gba"),
            ("rom/cq.gba", b"cq"),
            cover,
        ),
    )?;
    console.put(
        "not-png.hearth",
        &package(MANIFEST, game, Some(("cover.png", b"GIF89a"))),
    )?;
    console.put("not-zip.hearth", b"plain text")?;
    let truncated = package(MANIFEST, game, cover);
    console.put("truncated.hearth", &truncated[..truncated.len() / 2])?;

    let report = console.import_all()?;
    let mut reasons: Vec<_> = report
        .not_imported
        .iter()
        .map(|refused| (refused.file.file.as_str(), refused.reason))
        .collect();
    reasons.sort_by_key(|(name, _)| *name);
    assert_eq!(
        reasons,
        [
            ("extra.hearth", Reason::Damaged),
            ("newer.hearth", Reason::NeedsNewerHearth),
            ("no-game.hearth", Reason::Damaged),
            ("not-png.hearth", Reason::Damaged),
            ("not-zip.hearth", Reason::Damaged),
            ("ps1.hearth", Reason::NotRecognised),
            ("truncated.hearth", Reason::Damaged),
            ("unknown.hearth", Reason::NotRecognised),
            ("wrong-ext.hearth", Reason::NotRecognised),
        ]
    );
    assert!(console.titles()?.is_empty());
    assert!(console.incoming_is_empty()?);
    Ok(())
}

#[test]
fn a_package_whose_game_fails_its_checksum_is_damaged() -> TestResult {
    let console = Console::new()?;
    let game = b"a game long enough to find in the archive".as_slice();
    let mut bytes = zip_with(
        CompressionMethod::Stored,
        &[
            (
                "hearth.toml",
                MANIFEST.replace("cover = \"cover.png\"\n", "").as_bytes(),
            ),
            ("rom/cq.sfc", game),
        ],
    )?;
    let at = bytes
        .windows(game.len())
        .position(|window| window == game)
        .ok_or("game not stored")?;
    bytes[at] ^= 0xff;
    console.put("cq.hearth", &bytes)?;

    let report = console.import_all()?;
    assert_eq!(report.end, ImportEnd::Completed);
    assert_eq!(report.not_imported.len(), 1);
    assert_eq!(report.not_imported[0].reason, Reason::Damaged);
    assert!(console.titles()?.is_empty());
    assert!(console.incoming_is_empty()?);
    Ok(())
}

#[test]
fn damaged_packages_never_panic_and_never_import_other_content() -> TestResult {
    let console = Console::new()?;
    let original = package(MANIFEST, ("rom/cq.sfc", b"cq"), Some(("cover.png", PNG)));
    for (n, at) in (0..original.len()).step_by(3).enumerate() {
        let mut bytes = original.clone();
        bytes[at] = bytes[at].wrapping_add(1 + (n % 255) as u8);
        console.put("cq.hearth", &bytes)?;
        console.import_all()?;
        for game in console.library.games()? {
            assert_eq!(fs::read(&game.content)?, b"cq", "byte {at}");
            assert!(console.library.remove(&game.id)?);
        }
    }
    for end in 0..original.len() {
        console.put("cq.hearth", &original[..end])?;
        let report = console.import_all()?;
        assert!(report.imported.is_empty(), "{end} bytes");
    }
    assert!(console.incoming_is_empty()?);
    Ok(())
}

#[test]
fn stopping_discards_the_game_being_copied() -> TestResult {
    let console = Console::new()?;
    console.put("a.gba", b"a")?;
    console.put("b.gba", &vec![7; 3 << 20])?;
    let contents = console.scan()?;
    let interrupt = Interrupt::new();
    let report = console
        .library
        .import(&contents.games, &interrupt, |event| {
            if let ImportEvent::Progress { copied, .. } = event
                && copied > 1 << 20
            {
                interrupt.stop();
            }
        });
    assert_eq!(report.end, ImportEnd::Interrupted(Interruption::Stopped));
    assert_eq!(report.imported, [id_of(b"a")]);
    assert!(report.not_imported.is_empty());
    assert_eq!(console.titles()?, ["a"]);
    assert!(console.incoming_is_empty()?);
    Ok(())
}

#[test]
fn a_game_larger_than_the_free_space_is_skipped() -> TestResult {
    let console = Console::new()?;
    console.put("large.gba", b"")?;
    // Sparse: it takes no room on the drive.
    fs::File::options()
        .write(true)
        .open(console.drive.join("large.gba"))?
        .set_len(console.library.free_space()?)?;
    console.put("small.gba", b"small")?;
    let report = console.import_all()?;
    assert_eq!(report.end, ImportEnd::Completed);
    assert_eq!(report.imported, [id_of(b"small")]);
    let [refused] = report.not_imported.as_slice() else {
        return Err(format!("{:?}", report.not_imported).into());
    };
    assert_eq!(refused.file.file, "large.gba");
    assert_eq!(refused.reason, Reason::NotEnoughSpace);
    assert!(console.incoming_is_empty()?);
    Ok(())
}

#[test]
fn a_drive_removed_before_a_copy_ends_the_import() -> TestResult {
    let console = Console::new()?;
    console.put("a.gba", b"a")?;
    console.put("b.gba", b"b")?;
    let contents = console.scan()?;
    fs::remove_dir_all(&console.drive)?;
    let report = console.import(&contents.games);
    assert_eq!(
        report.end,
        ImportEnd::Interrupted(Interruption::DriveRemoved)
    );
    assert!(report.imported.is_empty());
    assert!(console.incoming_is_empty()?);
    Ok(())
}

#[test]
fn a_file_that_shrank_since_the_scan_is_damaged() -> TestResult {
    let console = Console::new()?;
    let path = console.put("a.gba", b"abcdef")?;
    let contents = console.scan()?;
    fs::write(path, b"abc")?;
    let report = console.import(&contents.games);
    assert_eq!(report.end, ImportEnd::Completed);
    assert_eq!(report.not_imported[0].reason, Reason::Damaged);
    Ok(())
}

#[test]
fn a_removed_game_keeps_its_record_and_gets_it_back() -> TestResult {
    let console = Console::new()?;
    console.put("Advance Wars.gba", b"aw")?;
    console.import_all()?;
    let id = id_of(b"aw");
    let played = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    let (library, player) = (&console.library, &console.player);
    library.set_favourite(player, &id, true)?;
    library.record_session(player, &id, played, Duration::from_secs(3600))?;
    let play = library.record_session(player, &id, played, Duration::from_secs(60))?;
    let kept = Play {
        favourite: true,
        play_time: Duration::from_secs(3660),
        last_played: Some(played),
    };
    assert_eq!(play, Some(kept));
    let content = console.library.game(&id)?.ok_or("aw")?.content;

    assert!(console.library.remove(&id)?);
    assert!(!console.library.remove(&id)?);
    assert!(!content.exists());
    assert_eq!(console.library.game(&id)?, None);
    assert!(console.library.games()?.is_empty());
    assert_eq!(library.set_favourite(player, &id, false)?, None);
    assert_eq!(library.history(player)?.get(&id), Some(&kept));
    assert!(!console.scan()?.games[0].already_on_console());

    console.import_all()?;
    assert!(console.library.game(&id)?.is_some());
    assert_eq!(library.history(player)?.get(&id), Some(&kept));
    Ok(())
}

fn database(console: &Console) -> rusqlite::Result<rusqlite::Connection> {
    rusqlite::Connection::open(console.library_root.join("library.sqlite"))
}

#[test]
fn opening_completes_an_import_interrupted_after_the_move() -> TestResult {
    let mut console = Console::new()?;
    console.put("a.gba", b"a")?;
    console.import_all()?;
    database(&console)?.execute("UPDATE games SET installed = 0", [])?;
    fs::write(console.library_root.join("incoming/left-over"), b"x")?;

    console.reopen()?;
    console.library.clear_leftovers()?;
    assert_eq!(console.titles()?, ["a"]);
    assert!(console.incoming_is_empty()?);
    Ok(())
}

#[test]
fn opening_completes_a_removal_interrupted_after_the_move() -> TestResult {
    let mut console = Console::new()?;
    console.put("a.gba", b"a")?;
    console.put("b.gba", b"b")?;
    console.import_all()?;
    let b = console.library.game(&id_of(b"b"))?.ok_or("b")?;
    fs::rename(
        b.content.parent().ok_or("no parent")?,
        console.library_root.join("incoming/removed"),
    )?;

    console.reopen()?;
    console.library.clear_leftovers()?;
    assert_eq!(console.titles()?, ["a"]);
    assert_eq!(console.library.game(&b.id)?, None);
    assert!(console.incoming_is_empty()?);
    Ok(())
}

#[test]
fn a_lost_database_never_deletes_games() -> TestResult {
    let mut console = Console::new()?;
    console.put("a.gba", b"a")?;
    console.import_all()?;
    let content = console.library.game(&id_of(b"a"))?.ok_or("a")?.content;
    for name in ["library.sqlite", "library.sqlite-wal", "library.sqlite-shm"] {
        let path = console.library_root.join(name);
        if path.exists() {
            fs::remove_file(path)?;
        }
    }

    console.reopen()?;
    assert!(console.titles()?.is_empty());
    assert!(content.exists());
    let report = console.import_all()?;
    assert_eq!(report.imported, [id_of(b"a")]);
    assert_eq!(fs::read(content)?, b"a");
    Ok(())
}

#[test]
fn rows_written_by_a_newer_version_survive_a_rollback() -> TestResult {
    let mut console = Console::new()?;
    console.put("a.gba", b"a")?;
    console.import_all()?;
    let future = id_of(b"future");
    let future_dir = console.library_root.join("games").join(future.to_string());
    fs::create_dir_all(future_dir.join("disc 1"))?;
    {
        let db = database(&console)?;
        db.execute_batch(
            "ALTER TABLE games ADD COLUMN rating INTEGER NOT NULL DEFAULT 0;
             CREATE TABLE collections (name TEXT PRIMARY KEY) STRICT;
             PRAGMA user_version = 2;",
        )?;
        db.execute(
            "INSERT INTO games (id, system, title, extension, size, added, installed)
             VALUES (?1, 'n64', 'Future', 'z64', 1, 0, 1)",
            [future.to_string()],
        )?;
    }

    console.reopen()?;
    assert_eq!(console.titles()?, ["a"]);
    assert!(future_dir.join("disc 1").exists());
    let installed: bool = database(&console)?.query_row(
        "SELECT installed FROM games WHERE id = ?1",
        [future.to_string()],
        |row| row.get(0),
    )?;
    assert!(installed);
    let version: i64 =
        database(&console)?.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    assert_eq!(version, 2);
    console.put("b.gba", b"b")?;
    console.import_all()?;
    assert_eq!(console.titles()?, ["a", "b"]);
    Ok(())
}

#[test]
fn a_large_drive_is_listed_and_imported_whole() -> TestResult {
    let console = Console::new()?;
    for n in 0..300 {
        console.put(
            &format!("set {}/Game {n:03} (USA).sfc", n % 7),
            format!("game {n}").as_bytes(),
        )?;
    }
    let contents = console.scan()?;
    assert_eq!(contents.games.len(), 300);
    assert_eq!(contents.games[0].title(), "Game 000");
    assert_eq!(contents.games[299].title(), "Game 299");
    let report = console.import(&contents.games);
    assert_eq!(report.imported.len(), 300);
    assert_eq!(console.library.games()?.len(), 300);
    Ok(())
}

#[test]
fn the_library_is_usable_from_several_threads() -> TestResult {
    let console = Console::new()?;
    for n in 0..50 {
        console.put(&format!("{n}.gba"), &vec![n; 64 << 10])?;
    }
    let contents = console.scan()?;
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| -> TestResult {
        let import = scope.spawn(|| {
            let report = console.import(&contents.games);
            done.store(true, std::sync::atomic::Ordering::Release);
            report
        });
        let mut reads = 0;
        while !done.load(std::sync::atomic::Ordering::Acquire) {
            let games = console.library.games()?;
            if let Some(game) = games.first() {
                console
                    .library
                    .set_favourite(&console.player, &game.id, true)?;
            }
            reads += 1;
        }
        assert!(reads > 0);
        let report = import.join().map_err(|_| "import thread panicked")?;
        assert_eq!(report.imported.len(), 50);
        Ok(())
    })?;
    assert_eq!(console.library.games()?.len(), 50);
    Ok(())
}

const _: () = {
    const fn shared_between_threads<T: Send + Sync>() {}
    shared_between_threads::<Library>();
    shared_between_threads::<Interrupt>();
};

#[test]
fn macos_archive_metadata_is_not_a_game() -> TestResult {
    let console = Console::new()?;
    console.put(
        "Sonic.zip",
        &zip(&[
            ("Sonic/Sonic (Europe).md", b"sonic"),
            ("__MACOSX/Sonic/._Sonic (Europe).md", b"apple double"),
            ("Sonic/.hidden.md", b"hidden"),
        ])?,
    )?;
    let contents = console.scan()?;
    let titles: Vec<_> = contents.games.iter().map(Candidate::title).collect();
    assert_eq!(titles, ["Sonic"]);
    Ok(())
}

#[test]
fn windows_recycle_bin_is_not_searched() -> TestResult {
    let console = Console::new()?;
    console.put("$RECYCLE.BIN/S-1-5-21/$R1AB2CD.sfc", b"deleted")?;
    console.put("System Volume Information/x.sfc", b"system")?;
    console.put("kept.sfc", b"kept")?;
    let contents = console.scan()?;
    let titles: Vec<_> = contents.games.iter().map(Candidate::title).collect();
    assert_eq!(titles, ["kept"]);
    Ok(())
}

#[test]
fn an_interrupted_scan_returns_nothing() -> TestResult {
    let console = Console::new()?;
    console.put("a.gba", b"a")?;
    let interrupt = Interrupt::new();
    interrupt.drive_removed();
    let contents = console.library.scan(
        std::slice::from_ref(&console.drive),
        SYSTEMS,
        &interrupt,
        |_| {},
    )?;
    assert_eq!(contents, None);
    Ok(())
}

#[test]
fn a_drive_reported_removed_ends_the_import() -> TestResult {
    let console = Console::new()?;
    console.put("a.gba", b"a")?;
    console.put("b.gba", b"b")?;
    let contents = console.scan()?;
    let interrupt = Interrupt::new();
    let report = console
        .library
        .import(&contents.games, &interrupt, |event| {
            if let ImportEvent::Imported(_) = event {
                interrupt.drive_removed();
            }
        });
    assert_eq!(
        report.end,
        ImportEnd::Interrupted(Interruption::DriveRemoved)
    );
    assert_eq!(report.imported, [id_of(b"a")]);
    Ok(())
}

/// Runs `work` while the drive is reported removed a moment later, as udisks2 does.
fn removed_late<T>(interrupt: &Interrupt, work: impl FnOnce() -> T) -> T {
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(100));
            interrupt.drive_removed();
        });
        work()
    })
}

/// A console, and a game on the drive that can be opened but not read since the scan.
fn unreadable_game() -> Result<(Console, Vec<Candidate>), Box<dyn std::error::Error>> {
    let console = Console::new()?;
    let game = console.put("a.gba", b"a")?;
    let games = console.scan()?.games;
    fs::remove_file(&game)?;
    fs::create_dir(&game)?;
    Ok((console, games))
}

#[test]
fn a_read_error_before_the_removal_is_reported_ends_the_import() -> TestResult {
    let (console, games) = unreadable_game()?;
    let interrupt = Interrupt::new();
    let report = removed_late(&interrupt, || {
        console.library.import(&games, &interrupt, |_| {})
    });
    assert_eq!(
        report.end,
        ImportEnd::Interrupted(Interruption::DriveRemoved)
    );
    assert_eq!(report.not_imported, []);
    Ok(())
}

#[test]
fn a_read_error_on_a_drive_that_stays_skips_the_game() -> TestResult {
    let (console, games) = unreadable_game()?;
    let report = console.import(&games);
    assert_eq!(report.end, ImportEnd::Completed);
    assert_eq!(report.not_imported.len(), 1);
    assert_eq!(report.not_imported[0].reason, Reason::Unreadable);
    Ok(())
}

#[test]
fn a_scan_that_cannot_read_a_drive_reported_removed_returns_nothing() -> TestResult {
    let console = Console::new()?;
    let interrupt = Interrupt::new();
    let gone = [console.drive.join("gone")];
    let contents = removed_late(&interrupt, || {
        console.library.scan(&gone, SYSTEMS, &interrupt, |_| {})
    })?;
    assert_eq!(contents, None);
    Ok(())
}

#[test]
fn files_that_fail_in_a_row_wait_for_a_removal_once() -> TestResult {
    let console = Console::new()?;
    let games = ["a.gba", "b.gba", "c.gba", "d.gba"];
    for name in games {
        console.put(name, name.as_bytes())?;
    }
    let candidates = console.scan()?.games;
    for name in games {
        fs::remove_file(console.drive.join(name))?;
        fs::create_dir(console.drive.join(name))?;
    }
    let start = std::time::Instant::now();
    let report = console.import(&candidates);
    assert_eq!(report.not_imported.len(), games.len());
    assert!(start.elapsed() < Duration::from_secs(4), "one wait of 2 s");
    Ok(())
}

#[test]
fn a_scan_that_loses_an_archive_to_a_removal_returns_nothing() -> TestResult {
    let console = Console::new()?;
    let archive = zip(&[("game.gba", b"game")])?;
    let paths = [
        console.put("a.zip", &archive)?,
        console.put("b.zip", &archive)?,
    ];
    let interrupt = Interrupt::new();
    let drive = std::slice::from_ref(&console.drive);
    let contents = removed_late(&interrupt, || {
        console.library.scan(drive, SYSTEMS, &interrupt, |files| {
            // The other one is listed, and not read yet.
            if files == 1 {
                for path in &paths {
                    let _ = fs::remove_file(path);
                }
            }
        })
    })?;
    assert_eq!(contents, None);
    Ok(())
}

#[test]
fn a_cover_over_the_limit_is_damaged() -> TestResult {
    let console = Console::new()?;
    let mut cover = PNG.to_vec();
    cover.resize(8 * 1024 * 1024 + 1, 0);
    console.put(
        "cq.hearth",
        &package(MANIFEST, ("rom/cq.sfc", b"cq"), Some(("cover.png", &cover))),
    )?;
    let report = console.import_all()?;
    assert_eq!(report.not_imported.len(), 1);
    assert_eq!(report.not_imported[0].reason, Reason::Damaged);
    Ok(())
}

#[test]
fn an_archive_with_a_huge_directory_is_not_read() -> TestResult {
    let console = Console::new()?;
    let mut end = b"PK\x05\x06".to_vec();
    end.extend([0; 6]);
    end.extend(1u16.to_le_bytes());
    end.extend((64u32 << 20).to_le_bytes());
    end.extend(0u32.to_le_bytes());
    end.extend(0u16.to_le_bytes());
    console.put("huge.hearth", &end)?;
    let report = console.import_all()?;
    assert_eq!(report.not_imported.len(), 1);
    assert_eq!(report.not_imported[0].reason, Reason::NotRecognised);
    Ok(())
}

/// A ZIP64 end of central directory record declaring `entries` and `size`, at offset 0.
fn zip64_end(entries: u64, size: u64) -> Vec<u8> {
    let mut bytes = b"PK\x06\x06".to_vec();
    bytes.extend(44u64.to_le_bytes());
    bytes.extend([0; 4 + 8]);
    bytes.extend(entries.to_le_bytes());
    bytes.extend(entries.to_le_bytes());
    bytes.extend(size.to_le_bytes());
    bytes.extend(0u64.to_le_bytes());
    bytes
}

/// A ZIP64 locator pointing at `offset`, then an end record whose entry count is
/// saturated.
fn zip64_tail(offset: u64) -> Vec<u8> {
    let mut bytes = b"PK\x06\x07".to_vec();
    bytes.extend(0u32.to_le_bytes());
    bytes.extend(offset.to_le_bytes());
    bytes.extend(1u32.to_le_bytes());
    bytes.extend(b"PK\x05\x06");
    bytes.extend([0; 4]);
    bytes.extend(u16::MAX.to_le_bytes());
    bytes.extend(u16::MAX.to_le_bytes());
    bytes.extend(46u32.to_le_bytes());
    bytes.extend(0u32.to_le_bytes());
    bytes.extend(0u16.to_le_bytes());
    bytes
}

#[test]
fn an_archive_with_a_huge_zip64_directory_is_not_read() -> TestResult {
    let console = Console::new()?;
    let mut huge_size = zip64_end(1, 64 << 20);
    huge_size.extend(zip64_tail(0));
    console.put("size.hearth", &huge_size)?;
    let mut many = zip64_end(10_000_000, 46);
    many.extend(zip64_tail(0));
    console.put("entries.hearth", &many)?;
    console.put("missing.hearth", &zip64_tail(1 << 40))?;
    let report = console.import_all()?;
    let reasons: Vec<_> = report
        .not_imported
        .iter()
        .map(|refused| refused.reason)
        .collect();
    assert_eq!(reasons, [Reason::NotRecognised; 3]);
    Ok(())
}

#[test]
fn end_records_beyond_the_comment_window_are_checked() -> TestResult {
    let console = Console::new()?;
    let mut bytes = zip64_end(10_000_000, 46);
    bytes.extend(zip64_tail(0));
    bytes.extend(vec![0; 65_560]);
    console.put("padded.hearth", &bytes)?;
    let report = console.import_all()?;
    assert_eq!(report.not_imported.len(), 1);
    assert_eq!(report.not_imported[0].reason, Reason::NotRecognised);
    Ok(())
}

#[test]
fn an_archive_with_two_zip64_records_is_refused() -> TestResult {
    let console = Console::new()?;
    // A small record the locator names, whose declared length does not reach the
    // locator, then a huge one ending at the locator that a searching reader would take.
    let mut bytes = zip64_end(1, 46);
    bytes[4..12].copy_from_slice(&0u64.to_le_bytes());
    bytes.extend(zip64_end(10_000_000, 46));
    bytes.extend(zip64_tail(0));
    console.put("two.hearth", &bytes)?;
    console.put("none.hearth", &[0; 100])?;
    let report = console.import_all()?;
    assert_eq!(report.not_imported.len(), 2);
    assert!(report.imported.is_empty());
    Ok(())
}

#[test]
fn headers_reaching_past_the_declared_directory_are_not_read() -> TestResult {
    let console = Console::new()?;
    let mut bytes = b"PK\x01\x02".to_vec();
    bytes.extend([0; 24]);
    bytes.extend(60_000u16.to_le_bytes());
    bytes.extend([0; 16]);
    bytes.extend(vec![b'a'; 60_000]);
    bytes.extend(b"PK\x05\x06");
    bytes.extend([0; 4]);
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(46u32.to_le_bytes());
    bytes.extend(0u32.to_le_bytes());
    bytes.extend(0u16.to_le_bytes());
    console.put("long-names.hearth", &bytes)?;
    let report = console.import_all()?;
    assert_eq!(report.not_imported.len(), 1);
    assert_eq!(report.not_imported[0].reason, Reason::NotRecognised);
    Ok(())
}

#[test]
fn a_fake_end_record_in_the_comment_is_checked_too() -> TestResult {
    let console = Console::new()?;
    let comment = "PK\u{5}\u{6}\0\0\0\0\0\0\u{1}\0\u{7f}\u{7f}\u{7f}\u{7f}\0\0\0\0\0\0";
    let mut writer = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in [
        ("hearth.toml", MANIFEST.as_bytes()),
        ("rom/cq.sfc", b"cq"),
        ("cover.png", PNG),
    ] {
        writer.start_file(name, SimpleFileOptions::default())?;
        writer.write_all(bytes)?;
    }
    writer.set_comment(comment)?;
    console.put("commented.hearth", &writer.finish()?.into_inner())?;
    let report = console.import_all()?;
    assert_eq!(report.not_imported.len(), 1);
    assert_eq!(report.not_imported[0].reason, Reason::NotRecognised);
    Ok(())
}

#[test]
fn a_row_written_before_a_crash_shows_no_game() -> TestResult {
    let mut console = Console::new()?;
    database(&console)?.execute(
        "INSERT INTO games (id, system, title, extension, size, added, installed)
         VALUES (?1, 'gba', 'Pending', 'gba', 1, 0, 0)",
        [id_of(b"pending").to_string()],
    )?;
    console.reopen()?;
    assert!(console.titles()?.is_empty());
    console.put("Pending.gba", b"pending")?;
    console.import_all()?;
    assert_eq!(console.titles()?, ["Pending"]);
    Ok(())
}

#[test]
fn a_leftover_from_replacing_a_directory_does_not_block_imports() -> TestResult {
    let mut console = Console::new()?;
    console.put("a.gba", b"a")?;
    console.import_all()?;
    fs::remove_file(console.library_root.join("library.sqlite"))?;
    console.reopen()?;
    fs::create_dir_all(console.library_root.join("incoming/replaced/left"))?;
    let report = console.import_all()?;
    assert_eq!(report.imported, [id_of(b"a")]);
    Ok(())
}

#[test]
fn removing_during_an_import_keeps_files_and_records_consistent() -> TestResult {
    let console = Console::new()?;
    for n in 0..40u8 {
        console.put(&format!("{n}.gba"), &vec![n; 32 << 10])?;
    }
    let contents = console.scan()?;
    std::thread::scope(|scope| -> TestResult {
        let import = scope.spawn(|| console.import(&contents.games));
        let mut removed = 0usize;
        while !import.is_finished() {
            for game in console.library.games()? {
                if console.library.remove(&game.id)? {
                    removed += 1;
                }
            }
        }
        let report = import.join().map_err(|_| "import thread panicked")?;
        assert_eq!(report.imported.len(), 40);
        assert_eq!(console.library.games()?.len(), 40 - removed);
        Ok(())
    })?;
    let games = console.library.games()?;
    for game in &games {
        assert!(game.content.is_file());
    }
    let directories = fs::read_dir(console.library_root.join("games"))?.count();
    assert_eq!(directories, games.len());
    Ok(())
}

#[test]
fn games_in_archives_are_named_after_their_archive_on_failure() -> TestResult {
    let console = Console::new()?;
    console.put("set.zip", &zip(&[("roms\\Game.sfc", b"game")])?)?;
    let contents = console.scan()?;
    assert_eq!(contents.games[0].title(), "Game");
    let name = contents.games[0].file_name();
    assert_eq!(name.file, "set.zip");
    assert_eq!(name.entry.as_deref(), Some("Game.sfc"));
    Ok(())
}

#[test]
fn files_are_under_the_library_root() -> TestResult {
    let console = Console::new()?;
    console.put("a.gba", b"a")?;
    console.import_all()?;
    let game = console.library.game(&id_of(b"a"))?.ok_or("a")?;
    let expected: &Path = &console
        .library_root
        .join("games")
        .join(id_of(b"a").to_string())
        .join("game.gba");
    assert_eq!(game.content, expected);
    Ok(())
}
