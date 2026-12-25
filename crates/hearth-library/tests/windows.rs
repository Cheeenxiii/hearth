//! Windows games: the folders that hold one, their files, their saves.

use std::fs;
use std::io::{self, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use hearth_games::{GameId, SystemId};
use hearth_library::{DISC_READER, DriveContents, Interrupt, Library, Place, Reason};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

mod program;

use program::program;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const SYSTEMS: &[SystemId] = &[SystemId::Gba, SystemId::Pc];

struct Console {
    dir: TempDir,
    library: Library,
}

impl Console {
    fn new() -> TestResult<Self> {
        let dir = tempfile::tempdir()?;
        for name in ["drive", "hearth", "catalog"] {
            fs::create_dir(dir.path().join(name))?;
        }
        let library = Library::open(
            &dir.path().join("hearth"),
            &dir.path().join("catalog"),
            Path::new(DISC_READER),
        )?;
        Ok(Self { dir, library })
    }

    /// Writes files on the drive.
    fn put(&self, files: &[(&str, &[u8])]) -> TestResult {
        for (path, bytes) in files {
            let path = self.dir.path().join("drive").join(path);
            fs::create_dir_all(path.parent().ok_or("no parent")?)?;
            fs::write(path, bytes)?;
        }
        Ok(())
    }

    fn scan(&self, systems: &[SystemId]) -> TestResult<DriveContents> {
        let drive = self.dir.path().join("drive");
        Ok(self
            .library
            .scan(&[drive], systems, &Interrupt::new(), |_| {})?
            .ok_or("scan interrupted")?)
    }

    fn titles(&self, systems: &[SystemId]) -> TestResult<Vec<String>> {
        let games = self.scan(systems)?.games;
        Ok(games.iter().map(|game| game.title().to_owned()).collect())
    }
}

#[test]
fn a_game_is_its_folder_whole() -> TestResult {
    let console = Console::new()?;
    let (start, data) = (program(300), b"the levels".as_slice());
    let config = program(900);
    console.put(&[
        ("Games/Star Quest (v1.2)/StarQuest.exe", &start),
        ("Games/Star Quest (v1.2)/Config.exe", &config),
        ("Games/Star Quest (v1.2)/Data/Levels.pak", data),
        ("Games/Star Quest (v1.2)/README.md", b"read me"),
        ("Games/Star Quest (v1.2)/Thumbs.db", b"litter"),
    ])?;
    let found = console.scan(SYSTEMS)?;
    assert_eq!(found.refused, []);
    let [game] = &found.games[..] else {
        return Err(format!("{:?}", found.games).into());
    };
    assert_eq!(game.title(), "Star Quest");

    let report = console
        .library
        .import(&found.games, Place::Console, &Interrupt::new(), |_| {});
    let digest = |bytes: &[u8]| <[u8; 32]>::from(Sha256::digest(bytes));
    let id = GameId::of_files(vec![
        digest(&start),
        digest(&config),
        digest(data),
        digest(b"read me"),
    ]);
    assert_eq!(report.imported, [id]);
    let games = console.library.games()?;
    let dir = games[0]
        .reachable_files()?
        .content_dir
        .clone()
        .ok_or("one file")?;
    assert_eq!(games[0].system, SystemId::Pc);
    assert_eq!(
        games[0].reachable_files()?.content,
        dir.join("StarQuest.exe")
    );
    assert_eq!(fs::read(dir.join("Data/Levels.pak"))?, data);
    assert!(!dir.join("Thumbs.db").exists());
    assert!(console.scan(SYSTEMS)?.games[0].already_on_console());
    Ok(())
}

#[test]
fn a_program_in_a_folder_of_programs_belongs_to_the_folder_above() -> TestResult {
    let console = Console::new()?;
    console.put(&[
        ("Quest/Binaries/Win64/Quest.exe", &program(300)),
        ("Quest/Content/data.pak", b"data"),
    ])?;
    let found = console.scan(SYSTEMS)?;
    console
        .library
        .import(&found.games, Place::Console, &Interrupt::new(), |_| {});
    let games = console.library.games()?;
    let dir = games[0]
        .reachable_files()?
        .content_dir
        .clone()
        .ok_or("one file")?;
    assert_eq!(games[0].title, "Quest");
    assert_eq!(
        games[0].reachable_files()?.content,
        dir.join("Binaries/Win64/Quest.exe")
    );
    assert!(dir.join("Content/data.pak").exists());
    Ok(())
}

#[test]
fn what_is_no_windows_game_is_not_offered() -> TestResult {
    let console = Console::new()?;
    console.put(&[
        ("Loose.exe", &program(300)),
        ("Drivers/setup.exe", &program(300)),
        ("Broken/game.exe", b"MZ, and nothing after"),
        ("Emulator/emulator.exe", &program(300)),
        ("Emulator/roms/Other Game.gba", b"a cartridge"),
    ])?;
    assert_eq!(console.titles(SYSTEMS)?, ["Other Game"]);
    assert_eq!(console.scan(SYSTEMS)?.refused, []);
    Ok(())
}

/// The games of an emulator's folder, wherever they are in it, count and not its program.
#[test]
fn an_emulator_hides_none_of_its_games() -> TestResult {
    let rom = b"a cartridge".as_slice();
    let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    archive.start_file("Zipped.gba", zip::write::SimpleFileOptions::default())?;
    archive.write_all(rom)?;
    let archive = archive.finish()?.into_inner();
    let console = Console::new()?;
    console.put(&[
        ("Zips/emulator.exe", &program(300)),
        ("Zips/roms/Zipped.zip", &archive),
        ("Texts/emulator.exe", &program(300)),
        ("Texts/roms/Cartridge.md", &[0; 0x2_0000]),
        ("Texts/readme.md", b"read me"),
        // A name the console cannot keep.
        ("Names/emulator.exe", &program(300)),
        ("Names/bad\\name", b"x"),
        ("Names/roms/Named.gba", rom),
    ])?;
    let systems = &[SystemId::Gba, SystemId::Md, SystemId::Pc];
    let titles = console.titles(systems)?;
    for title in ["Zipped", "Cartridge", "Named"] {
        assert!(titles.contains(&title.to_owned()), "{titles:?}");
    }
    assert!(
        !titles
            .iter()
            .any(|title| ["Zips", "Texts", "Names"].contains(&&**title))
    );
    assert_eq!(console.scan(systems)?.refused, []);
    Ok(())
}

/// A package that cannot be imported is still told, not taken for a file of a game.
#[test]
fn a_package_is_never_part_of_a_windows_game() -> TestResult {
    let console = Console::new()?;
    console.put(&[
        ("Downloads/tool.exe", &program(300)),
        ("Downloads/Game.hearth", b"no archive"),
    ])?;
    let found = console.scan(SYSTEMS)?;
    assert_eq!(found.games, []);
    assert_eq!(found.refused[0].file.file, "Game.hearth");
    Ok(())
}

/// What looks like a console's game in a Windows game is a file of that game.
#[test]
fn a_game_hides_what_is_in_it() -> TestResult {
    let console = Console::new()?;
    console.put(&[
        ("Quest/Quest.exe", &program(300)),
        ("Quest/readme.md", b"read me"),
        ("Quest/music.cue", b"no sheet"),
        ("Quest/Tools/Editor/Editor.exe", &program(300)),
    ])?;
    let found = console.scan(&[SystemId::Md, SystemId::Ps1, SystemId::Pc])?;
    assert_eq!(found.games.len(), 1);
    assert_eq!(found.games[0].title(), "Quest");
    assert_eq!(found.refused, []);
    Ok(())
}

#[test]
fn a_folder_of_programs_is_no_game_without_the_rest_of_it() -> TestResult {
    let console = Console::new()?;
    console.put(&[
        ("bin/x64/quest.exe", &program(300)),
        ("Old Quest/System/Quest.exe", &program(300)),
        ("Old Quest/Maps/one.map", b"a map"),
        ("Old Quest/setup.exe", &program(900)),
    ])?;
    assert_eq!(console.titles(SYSTEMS)?, ["Old Quest"]);
    Ok(())
}

#[test]
fn a_console_without_the_engine_finds_none() -> TestResult {
    let console = Console::new()?;
    console.put(&[("Quest/Quest.exe", &program(300))])?;
    assert_eq!(console.titles(&[SystemId::Gba])?, [""; 0]);
    Ok(())
}

#[test]
fn an_image_beside_the_folder_is_the_cover() -> TestResult {
    let console = Console::new()?;
    console.put(&[
        ("Quest v1.2/Quest.exe", &program(300)),
        ("quest v1.2.png", b"an image"),
    ])?;
    assert!(console.scan(SYSTEMS)?.games[0].has_cover());
    Ok(())
}

#[test]
fn a_path_the_console_cannot_keep_refuses_the_game() -> TestResult {
    let console = Console::new()?;
    console.put(&[
        ("Quest/Quest.exe", &program(300)),
        ("Quest/a.dat", b"a"),
        ("Quest/A.dat", b"b"),
    ])?;
    let found = console.scan(SYSTEMS)?;
    assert_eq!(found.games, []);
    assert_eq!(found.refused[0].reason, Reason::NotRecognised);
    assert_eq!(found.refused[0].file.file, "Quest");
    Ok(())
}

/// A package of `system`, whose game is `game/bin/quest.exe` and whose files are `files`.
fn package(system: &str, folder: Option<&str>, files: &[(&str, &[u8])]) -> TestResult<Vec<u8>> {
    let folder = folder.map_or_else(String::new, |folder| format!("folder = \"{folder}\"\n"));
    let manifest = format!(
        "format = 1\ntitle = \"Star Quest\"\nsystem = \"{system}\"\n\
         game = \"game/bin/quest.exe\"\n{folder}"
    );
    let mut writer = ZipWriter::new(io::Cursor::new(Vec::new()));
    for (name, bytes) in [("hearth.toml", manifest.as_bytes())].iter().chain(files) {
        writer.start_file(*name, SimpleFileOptions::default())?;
        writer.write_all(bytes)?;
    }
    Ok(writer.finish()?.into_inner())
}

#[test]
fn a_package_holds_the_folder_of_a_game() -> TestResult {
    let console = Console::new()?;
    let start = program(300);
    let files: [(&str, &[u8]); 4] = [
        ("game/bin/quest.exe", &start),
        ("game/data/levels.pak", b"the levels"),
        ("game/Thumbs.db", b"litter"),
        ("notes.txt", b"beside the game"),
    ];
    console.put(&[("a.hearth", &package("pc", Some("game"), &files)?)])?;
    let found = console.scan(SYSTEMS)?;
    assert_eq!(found.refused, []);
    let report = console
        .library
        .import(&found.games, Place::Console, &Interrupt::new(), |_| {});
    let digest = |bytes: &[u8]| <[u8; 32]>::from(Sha256::digest(bytes));
    let id = GameId::of_files(vec![digest(&start), digest(b"the levels")]);
    assert_eq!(report.imported, [id]);
    let games = console.library.games()?;
    let files = games[0].reachable_files()?;
    let dir = files.content_dir.clone().ok_or("one file")?;
    assert_eq!(games[0].title, "Star Quest");
    assert_eq!(files.content, dir.join("bin/quest.exe"));
    assert_eq!(fs::read(dir.join("data/levels.pak"))?, b"the levels");
    Ok(())
}

#[test]
fn a_package_that_does_not_say_its_folder_well_is_refused() -> TestResult {
    let start = program(300);
    let game: (&str, &[u8]) = ("game/bin/quest.exe", &start);
    for (system, folder, files, reason) in [
        ("pc", None, vec![game], Reason::Damaged),
        ("gba", Some("game"), vec![game], Reason::Damaged),
        ("pc", Some("other"), vec![game], Reason::Damaged),
        ("pc", Some(""), vec![game], Reason::Damaged),
        (
            "pc",
            Some("game"),
            vec![game, ("game/a.dat", b"a"), ("game/A.dat", b"b")],
            Reason::NotRecognised,
        ),
        (
            "pc",
            Some("game"),
            vec![game, ("game/../../a.dat", b"a")],
            Reason::NotRecognised,
        ),
    ] {
        let console = Console::new()?;
        console.put(&[("a.hearth", &package(system, folder, &files)?)])?;
        let found = console.scan(SYSTEMS)?;
        assert_eq!(found.games, [], "{system} {folder:?}");
        assert_eq!(found.refused[0].reason, reason, "{system} {folder:?}");
    }
    Ok(())
}

/// Overlays leave a directory that nobody can open when the engine is killed.
#[test]
fn a_save_with_a_closed_directory_is_listed_and_deleted() -> TestResult {
    let console = Console::new()?;
    let profile = console.library.create_profile("cat")?.id;
    let game = GameId::from_digest([7; 32]);
    let save = console
        .library
        .create_save_dir(&profile, &game)?
        .ok_or("no such profile")?;
    fs::write(save.join("progress"), b"level 2")?;
    let closed = save.join("work/work");
    fs::create_dir_all(&closed)?;
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o0))?;
    assert_eq!(console.library.saves()?[0].size, 7);
    assert!(console.library.delete_save(&profile, &game)?);
    let removed = console.dir.path().join("hearth/saves/.removed");
    assert_eq!(fs::read_dir(removed)?.count(), 0);
    Ok(())
}
