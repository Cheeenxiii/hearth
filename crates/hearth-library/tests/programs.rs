//! Installing native games and apps from the recipes of a drive.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime};

use hearth_games::{GameId, Packed, SystemId, Unpacking};
use hearth_library::{
    DriveContents, FoundRecipe, Game, GamesDriveId, InstallProgress, Interrupt, Interruption,
    Library, NotInstalled, PreparationFailed, Preparer, Reason, UnpackFailed, Unpacker,
};
use hearth_recipe::Kind;
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

type Boxed = Box<dyn std::error::Error>;
type TestResult = Result<(), Boxed>;

/// The headers of a 64 by 64 PNG image, all the library reads of a cover.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x40\0\0\0\x40\x08\x06\0\0\0\0\0\0\0\
\0\0\0\0IDAT\0\0\0\0";

/// Unpacks with `tar`, which also stands for the reader of the file system of an AppImage.
struct Tar;

impl Unpacker for Tar {
    fn unpack(
        &self,
        unpacking: Unpacking<'_>,
        is_stopped: &dyn Fn() -> bool,
    ) -> Result<(), UnpackFailed> {
        let unpack = || -> io::Result<bool> {
            let mut archive = File::open(unpacking.archive)?;
            if let Packed::SquashFs { offset } = unpacking.format {
                archive.seek(SeekFrom::Start(offset))?;
            }
            let mut tar = Command::new("tar")
                .args(["--extract", "--directory"])
                .arg(unpacking.directory)
                .stdin(archive)
                .stderr(std::process::Stdio::null())
                .spawn()?;
            loop {
                if let Some(status) = tar.try_wait()? {
                    return Ok(status.success());
                }
                if is_stopped() {
                    tar.kill()?;
                }
                thread::sleep(Duration::from_millis(1));
            }
        };
        match unpack() {
            Ok(true) => Ok(()),
            _ => Err(UnpackFailed),
        }
    }
}

/// Hides more than the recipe says in a directory that cannot be read.
struct Hides;

impl Unpacker for Hides {
    fn unpack(
        &self,
        unpacking: Unpacking<'_>,
        _is_stopped: &dyn Fn() -> bool,
    ) -> Result<(), UnpackFailed> {
        let hidden = unpacking.directory.join("hidden");
        put(&hidden, "large", 0o600)
            .and_then(|()| fs::write(hidden.join("large"), [0; 101]))
            .and_then(|()| fs::set_permissions(hidden, fs::Permissions::from_mode(0o0)))
            .map_err(|_| UnpackFailed)
    }
}

/// Writes until it is stopped.
struct Fills;

impl Unpacker for Fills {
    fn unpack(
        &self,
        unpacking: Unpacking<'_>,
        is_stopped: &dyn Fn() -> bool,
    ) -> Result<(), UnpackFailed> {
        for name in 0.. {
            if is_stopped() {
                break;
            }
            fs::write(unpacking.directory.join(name.to_string()), "more")
                .map_err(|_| UnpackFailed)?;
        }
        Err(UnpackFailed)
    }
}

/// Fails because the drive that it writes to went, which is told a little later.
struct Unplugs(Arc<Interrupt>);

impl Unpacker for Unplugs {
    fn unpack(
        &self,
        _unpacking: Unpacking<'_>,
        _is_stopped: &dyn Fn() -> bool,
    ) -> Result<(), UnpackFailed> {
        let interrupt = Arc::clone(&self.0);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            interrupt.drive_removed();
        });
        Err(UnpackFailed)
    }
}

/// A console, and a drive with a recipe and its downloads.
struct Place {
    dir: TempDir,
    library: Library,
}

/// A download, as the recipe describes it beside its address, size and SHA-256.
struct Part<'a> {
    name: &'a str,
    bytes: Vec<u8>,
    keys: &'a str,
}

impl Place {
    fn new() -> Result<Self, Boxed> {
        let dir = tempfile::tempdir()?;
        fs::create_dir(dir.path().join("drive"))?;
        let library = open(dir.path(), Tar)?;
        Ok(Self { dir, library })
    }

    fn with_unpacker(unpacker: impl Unpacker + 'static) -> Result<Self, Boxed> {
        let dir = tempfile::tempdir()?;
        fs::create_dir(dir.path().join("drive"))?;
        let library = open(dir.path(), unpacker)?;
        Ok(Self { dir, library })
    }

    fn drive(&self) -> PathBuf {
        self.dir.path().join("drive")
    }

    /// Puts on the drive a recipe with `parts`, the text `more` and its own `files`.
    fn write(&self, parts: &[Part<'_>], more: &str, files: &[(&str, u32)]) -> TestResult {
        let mut recipe = format!(
            "format = 1\nid = \"example-quest\"\nrevision = 1\ntitle = \"Example Quest\"\n\
             version = \"1.0\"\nlicence = \"MIT\"\nsources = \"https://example.org/quest\"\n\
             build = \"official\"\nexec = [\"{{program}}/bin/quest\"]\n{more}\n"
        );
        for part in parts {
            fs::write(self.drive().join(part.name), &part.bytes)?;
            let digest: String = Sha256::digest(&part.bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            recipe += &format!(
                "[[download]]\nurl = \"https://example.org/{}\"\nsize = {}\nsha256 = \"{digest}\"\n{}\n",
                part.name,
                part.bytes.len(),
                part.keys
            );
        }
        let path = self.drive().join("quest.hearth-recipe");
        let mut archive = ZipWriter::new(File::create(path)?);
        archive.start_file("recipe.toml", SimpleFileOptions::default())?;
        archive.write_all(recipe.as_bytes())?;
        for (name, mode) in files {
            archive.start_file(*name, SimpleFileOptions::default().unix_permissions(*mode))?;
            archive.write_all(if *name == "cover.png" { PNG } else { b"recipe" })?;
        }
        archive.finish()?;
        Ok(())
    }

    fn scan(&self) -> Result<DriveContents, Boxed> {
        self.scan_for(&[SystemId::Gba, SystemId::Native])
    }

    fn scan_for(&self, systems: &[SystemId]) -> Result<DriveContents, Boxed> {
        let interrupt = Interrupt::new();
        let scanned = self
            .library
            .scan(&[self.drive()], systems, &interrupt, |_| {})?;
        Ok(scanned.ok_or("the scan was interrupted")?)
    }

    fn found(&self) -> Result<FoundRecipe, Boxed> {
        Ok(self.scan()?.recipes.pop().ok_or("no recipe")?)
    }

    fn install(&self, files: &[(&str, &str)]) -> Result<Result<Game, NotInstalled>, Boxed> {
        self.install_at(hearth_library::Place::Console, files)
    }

    fn install_at(
        &self,
        place: hearth_library::Place,
        files: &[(&str, &str)],
    ) -> Result<Result<Game, NotInstalled>, Boxed> {
        let files: BTreeMap<_, _> = files
            .iter()
            .map(|(id, name)| ((*id).to_owned(), self.drive().join(name)))
            .collect();
        let found = self.found()?;
        let interrupt = Interrupt::new();
        let installed = self
            .library
            .install_program(&found, &files, place, &interrupt, |_| {});
        // Whatever the end, nothing stays of the installation.
        let left = fs::read_dir(self.dir.path().join("library/incoming"))?.count();
        assert_eq!(left, 0);
        Ok(installed)
    }

    fn refusal(&self) -> Result<Option<Reason>, Boxed> {
        match self.install(&[])? {
            Err(NotInstalled::Failed(reason)) => Ok(Some(reason)),
            Err(other) => Err(format!("{other:?}").into()),
            Ok(_) => Ok(None),
        }
    }
}

/// The directory of the files of an installed program.
fn content_of(game: &Game) -> Result<PathBuf, Boxed> {
    let files = game.files.as_ref().ok_or("its drive is away")?;
    Ok(files.content_dir.clone().ok_or("no directory")?)
}

fn recipe_of(game: &Game) -> Result<PathBuf, Boxed> {
    let files = game.files.as_ref().ok_or("its drive is away")?;
    Ok(files.content.clone())
}

/// Gives its next title to the program whose recipe is `path`, as an update cut short does.
fn rename_in(path: &Path) -> io::Result<()> {
    let recipe = fs::read_to_string(path)?.replace("Example Quest", "Example Quest II");
    fs::write(path, recipe)
}

fn open(data: &Path, unpacker: impl Unpacker + 'static) -> Result<Library, Boxed> {
    let library = Library::open(data, &data.join("catalog"), Path::new("disc"))?;
    Ok(library.with_unpacker(unpacker))
}

/// A tar archive of what `fill` puts in a directory.
fn tar(fill: impl FnOnce(&Path) -> io::Result<()>) -> Result<Vec<u8>, Boxed> {
    let dir = tempfile::tempdir()?;
    fill(dir.path())?;
    let output = Command::new("tar")
        .args(["--create", "--file=-", "--directory"])
        .arg(dir.path())
        .arg(".")
        .output()?;
    Ok(output.stdout)
}

fn put(root: &Path, path: &str, mode: u32) -> io::Result<()> {
    let path = root.join(path);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, "download")?;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

/// An AppImage: a program, then what `fill` puts in its file system.
fn app_image(fill: impl FnOnce(&Path) -> io::Result<()>) -> Result<Vec<u8>, Boxed> {
    let mut image = vec![0; 64];
    image[..6].copy_from_slice(b"\x7fELF\x02\x01");
    image[40..48].copy_from_slice(&64u64.to_le_bytes());
    image.extend(tar(fill)?);
    Ok(image)
}

const TAR: &str = "kind = \"tar\"\nunpacked = 100";

fn quest() -> Result<Part<'static>, Boxed> {
    Ok(Part {
        name: "quest.tar",
        bytes: tar(|root| {
            put(root, "quest-1.0/bin/quest", 0o700)?;
            put(root, "quest-1.0/data/quest.cfg", 0o600)?;
            symlink("../data", root.join("quest-1.0/bin/data"))?;
            put(root, "readme.txt", 0o600)
        })?,
        keys: "kind = \"tar\"\nunpacked = 100\nroot = \"quest-1.0\"",
    })
}

fn read(root: &Path, path: &str) -> Result<String, Boxed> {
    fs::read_to_string(root.join(path)).map_err(|error| format!("{path}: {error}").into())
}

#[test]
fn a_program_is_put_together_from_its_downloads_and_the_player_s_files() -> TestResult {
    let place = Place::new()?;
    let list = Part {
        name: "list.txt",
        bytes: b"list".to_vec(),
        keys: "kind = \"file\"\nname = \"List\"\ninto = \"data/more\"",
    };
    let files = r#"
type = "app"
[[file]]
id = "original"
label = "Your copy"
extensions = ["exa"]
[[file]]
id = "extra"
label = "Its extension"
names = ["EXTRA.DAT"]
place = "home/.quest/"
[[file]]
id = "folder"
label = "Its folder"
folder_with = "quest.dat"
[[file]]
id = "patch"
label = "Its patch"
extensions = ["pat"]
optional = true
"#;
    place.write(
        &[quest()?, list],
        files,
        &[("program/data/quest.cfg", 0o644), ("home/start", 0o755)],
    )?;
    let drive = place.drive();
    fs::create_dir_all(drive.join("Copy/levels"))?;
    for name in ["Quest.EXA", "extra.dat", "Copy/Quest.dat", "Copy/levels/1"] {
        fs::write(drive.join(name), name)?;
    }

    let found = place.found()?;
    assert_eq!(
        found.parts.offered,
        [
            vec![drive.join("Quest.EXA")],
            vec![drive.join("extra.dat")],
            vec![drive.join("Copy")],
            vec![],
        ]
    );
    let given = [("original", "Quest.EXA"), ("extra", "extra.dat")];
    let without = place.install(&given)?;
    assert!(matches!(without, Err(NotInstalled::LacksFile(id)) if id == "folder"));

    let given = [given[0], given[1], ("folder", "Copy")];
    let game = place
        .install(&given)?
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(game.id, GameId::of_recipe("example-quest"));
    assert_eq!(game.system, SystemId::Native);
    assert_eq!(game.program, Some(Kind::App));
    assert_eq!(game.title, "Example Quest");
    let content = content_of(&game)?;
    assert_eq!(recipe_of(&game)?, content.join("recipe.toml"));
    for (path, text) in [
        ("content/program/bin/quest", "download"),
        ("content/program/bin/data/quest.cfg", "recipe"),
        ("content/program/data/more/List", "list"),
        ("content/home/start", "recipe"),
        ("files/given/original.exa", "Quest.EXA"),
        ("files/home/.quest/EXTRA.DAT", "extra.dat"),
        ("files/given/folder/Quest.dat", "Copy/Quest.dat"),
        ("files/given/folder/levels/1", "Copy/levels/1"),
    ] {
        assert_eq!(read(&content, path)?, text, "{path}");
    }
    assert!(!content.join("content/program/readme.txt").exists());
    for (path, mode) in [
        ("content/program/bin/quest", 0o755),
        ("content/program/data/quest.cfg", 0o644),
        ("content/home/start", 0o755),
        ("files/given/original.exa", 0o644),
    ] {
        let found = fs::metadata(content.join(path))?.permissions().mode();
        assert_eq!(found & 0o777, mode, "{path}");
    }
    Ok(())
}

#[test]
fn a_new_version_takes_the_place_of_the_other() -> TestResult {
    let place = Place::new()?;
    place.write(&[quest()?], "type = \"game\"", &[("program/old", 0o644)])?;
    let old = place.install(&[])?.map_err(|error| format!("{error:?}"))?;
    place.write(&[quest()?], "type = \"game\"", &[("program/new", 0o644)])?;
    let new = place.install(&[])?.map_err(|error| format!("{error:?}"))?;
    assert_eq!(new.id, old.id);
    let content = content_of(&new)?;
    assert!(content.join("content/program/new").exists());
    assert!(!content.join("content/program/old").exists());
    assert_eq!(place.library.games()?.len(), 1);
    Ok(())
}

#[test]
fn a_file_already_on_the_console_is_not_copied() -> TestResult {
    let place = Place::new()?;
    let file =
        "type = \"game\"\n[[file]]\nid = \"original\"\nlabel = \"A\"\nextensions = [\"exa\"]";
    place.write(&[quest()?], file, &[])?;
    let original = place.drive().join("quest.exa");
    fs::write(&original, "original")?;
    let game = place
        .install(&[("original", "quest.exa")])?
        .map_err(|error| format!("{error:?}"))?;
    let content = content_of(&game)?;
    let linked = fs::metadata(content.join("files/given/original.exa"))?;
    assert_eq!(linked.ino(), fs::metadata(original)?.ino());
    Ok(())
}

#[test]
fn only_what_the_recipe_describes_is_taken_and_from_the_recipe_that_was_read() -> TestResult {
    let place = Place::new()?;
    let file =
        "type = \"game\"\n[[file]]\nid = \"original\"\nlabel = \"A\"\nextensions = [\"exa\"]";
    place.write(&[quest()?], file, &[("program/first", 0o644)])?;
    fs::write(place.drive().join("quest.exa"), "original")?;
    fs::write(place.drive().join("notes.txt"), "something else")?;
    let other = place.install(&[("original", "notes.txt")])?;
    assert!(matches!(other, Err(NotInstalled::DriveLacksFile(id)) if id == "original"));

    let found = place.found()?;
    let original = place.drive().join("quest.exa");
    assert_eq!(found.brings(&BTreeMap::new()), 1);
    let files = BTreeMap::from([("original".to_owned(), original)]);
    assert_eq!(found.brings(&files), 2);
    // The same recipe, with other files of its own.
    place.write(&[quest()?], file, &[("program/second", 0o644)])?;
    let interrupt = Interrupt::new();
    let changed = place.library.install_program(
        &found,
        &files,
        hearth_library::Place::Console,
        &interrupt,
        |_| {},
    );
    assert!(matches!(
        changed,
        Err(NotInstalled::Failed(Reason::Damaged))
    ));
    assert_eq!(place.library.games()?, []);
    Ok(())
}

#[test]
fn a_download_that_is_missing_is_told_from_one_that_is_damaged() -> TestResult {
    let place = Place::new()?;
    let quest = quest()?;
    let size = quest.bytes.len();
    place.write(&[quest], "type = \"game\"", &[])?;
    let on_drive = place.drive().join("quest.tar");

    // Found by its size and its content, whatever its name, even beside one that is damaged.
    fs::rename(&on_drive, place.drive().join("renamed"))?;
    fs::write(place.drive().join("another"), vec![1; size])?;
    assert_eq!(place.refusal()?, None);

    fs::write(&on_drive, vec![1; size])?;
    assert_eq!(place.refusal()?, None);
    fs::remove_file(&on_drive)?;

    fs::remove_file(place.drive().join("renamed"))?;
    assert!(matches!(
        place.install(&[])?,
        Err(NotInstalled::LacksDownload(0))
    ));

    fs::write(&on_drive, vec![1; size])?;
    assert_eq!(place.refusal()?, Some(Reason::Damaged));
    Ok(())
}

#[test]
fn what_an_archive_may_hold_is_limited() -> TestResult {
    let place = Place::new()?;
    let part = |name, bytes| Part {
        name,
        bytes,
        keys: TAR,
    };
    let two = |second: &str| -> Result<[Part<'static>; 2], Boxed> {
        Ok([
            part("one.tar", tar(|root| put(root, "data/quest.cfg", 0o644))?),
            part("two.tar", tar(|root| put(root, second, 0o644))?),
        ])
    };
    place.write(&two("data/other.cfg")?, "type = \"game\"", &[])?;
    assert_eq!(place.refusal()?, None);
    for (case, parts) in [
        // The same file twice, and a file where the other has a directory.
        Vec::from(two("data/quest.cfg")?),
        Vec::from(two("data")?),
        vec![part(
            "a.tar",
            tar(|root| fs::write(root.join("large"), [0; 101]))?,
        )],
        vec![part("a.tar", b"no archive".to_vec())],
        vec![Part {
            keys: "kind = \"tar\"\nunpacked = 100\nroot = \"missing\"",
            ..part("a.tar", tar(|root| put(root, "quest", 0o755))?)
        }],
    ]
    .into_iter()
    .enumerate()
    {
        place.write(&parts, "type = \"game\"", &[])?;
        assert_eq!(place.refusal()?, Some(Reason::NotInstalled), "{case}");
    }
    // What the first installation left is whole.
    assert_eq!(place.library.games()?.len(), 1);
    Ok(())
}

#[test]
fn an_unpacker_cannot_pass_the_limits() -> TestResult {
    for place in [Place::with_unpacker(Hides)?, Place::with_unpacker(Fills)?] {
        place.write(&[quest()?], "type = \"game\"", &[])?;
        assert_eq!(place.refusal()?, Some(Reason::NotInstalled));
    }
    Ok(())
}

/// Writes the bytes that the recipe's own `home/writes` says, unless the player's file is
/// empty.
struct Prepares;

impl Preparer for Prepares {
    fn prepare(
        &self,
        content: &Path,
        content_dir: &Path,
        progress: &mut dyn FnMut(u32),
        _is_stopped: &dyn Fn() -> bool,
    ) -> Result<(), PreparationFailed> {
        assert_eq!(content, content_dir.join("recipe.toml"));
        let mut prepare = || -> io::Result<bool> {
            if fs::read(content_dir.join("files/given/original.exa"))?.is_empty() {
                return Ok(false);
            }
            progress(500);
            let bytes = fs::metadata(content_dir.join("content/home/writes"))?.len();
            fs::create_dir(content_dir.join("setup/home"))?;
            let prepared = File::create(content_dir.join("setup/home/prepared"))?;
            prepared.set_len(bytes)?;
            Ok(true)
        };
        match prepare() {
            Ok(true) => Ok(()),
            Ok(false) => Err(PreparationFailed::Refused("it is empty".to_owned())),
            Err(_) => Err(PreparationFailed::Failed),
        }
    }
}

#[test]
fn the_player_s_files_are_prepared_or_refused() -> TestResult {
    let Place { dir, library } = Place::new()?;
    let place = Place {
        dir,
        library: library.with_preparer(Prepares),
    };
    let write = |space: u64| {
        let more = format!(
            "type = \"game\"\nprepare = {{ exec = [\"{{program}}/quest\"], space = {space} }}\n\
             [[file]]\nid = \"original\"\nlabel = \"A\"\nextensions = [\"exa\"]"
        );
        place.write(&[quest()?], &more, &[("home/writes", 0o644)])
    };
    let given = [("original", "quest.exa")];
    let original = place.drive().join("quest.exa");

    write(6)?;
    fs::write(&original, "")?;
    let refused = place.install(&given)?;
    assert!(matches!(refused, Err(NotInstalled::Refused(why)) if why == "it is empty"));
    assert!(place.library.games()?.is_empty());

    fs::write(&original, "original")?;
    let game = place
        .install(&given)?
        .map_err(|error| format!("{error:?}"))?;
    let prepared = content_of(&game)?;
    let prepared = fs::metadata(prepared.join("setup/home/prepared"))?;
    assert_eq!(prepared.len(), 6);

    write(5)?;
    assert!(matches!(
        place.install(&given)?,
        Err(NotInstalled::Failed(Reason::NotInstalled))
    ));
    Ok(())
}

#[test]
fn an_update_takes_the_player_s_files_of_the_other_version() -> TestResult {
    let place = Place::new()?;
    let file = |id: &str, keys: &str| {
        format!("[[file]]\nid = \"{id}\"\nlabel = \"A\"\noptional = true\n{keys}\n")
    };
    let recipe = |files: &[String]| {
        place.write(
            &[quest()?],
            &format!("type = \"game\"\n{}", files.concat()),
            &[],
        )
    };
    recipe(&[
        file("given", "extensions = [\"exa\"]"),
        file("placed", "extensions = [\"dat\"]\nplace = \"home/placed\""),
        file(
            "named",
            "names = [\"One.dat\", \"Two.dat\"]\nplace = \"program/data/\"",
        ),
        file("folder", "folder_with = \"quest.dat\""),
        file("absent", "names = [\"absent\"]"),
        file("dropped", "names = [\"dropped\"]"),
    ])?;
    assert_eq!(place.library.known_program(&place.found()?.recipe)?, None);
    let drive = place.drive();
    fs::create_dir(drive.join("Copy"))?;
    for name in ["a.exa", "b.dat", "two.dat", "dropped", "Copy/quest.dat"] {
        fs::write(drive.join(name), name)?;
    }
    let game = place
        .install(&[
            ("given", "a.exa"),
            ("placed", "b.dat"),
            ("named", "two.dat"),
            ("folder", "Copy"),
            ("dropped", "dropped"),
        ])?
        .map_err(|error| format!("{error:?}"))?;
    let content = content_of(&game)?;

    // The new version has other places for some, and needs another name of one.
    recipe(&[
        file(
            "given",
            "extensions = [\"exa\", \"exb\"]\nplace = \"home/given\"",
        ),
        file("placed", "extensions = [\"dat\"]"),
        file("named", "names = [\"One.dat\", \"Two.dat\"]"),
        file(
            "folder",
            "folder_with = \"quest.dat\"\nplace = \"program/copy\"",
        ),
        file("absent", "names = [\"absent\"]"),
        file("new", "names = [\"dropped\"]"),
    ])?;
    let found = place.found()?;
    let known = place
        .library
        .known_program(&found.recipe)?
        .ok_or("the program is not known")?;
    assert!(known.installed);
    assert_eq!(known.revision, 1);
    let files = [
        ("folder", "files/given/folder"),
        ("given", "files/given/given.exa"),
        ("named", "files/program/data/Two.dat"),
    ]
    .map(|(id, path)| (id.to_owned(), content.join(path)));
    assert_eq!(known.files, BTreeMap::from(files));

    let interrupt = Interrupt::new();
    place
        .library
        .install_program(
            &found,
            &known.files,
            hearth_library::Place::Console,
            &interrupt,
            |_| {},
        )
        .map_err(|error| format!("{error:?}"))?;
    for (path, text) in [
        ("files/home/given", "a.exa"),
        ("files/given/named.dat", "two.dat"),
        ("files/program/copy/quest.dat", "Copy/quest.dat"),
    ] {
        assert_eq!(read(&content, path)?, text, "{path}");
    }
    assert!(!content.join("files/given/given.exa").exists());

    place.library.remove(&game.id, |_| {})?;
    let known = place.library.known_program(&found.recipe)?;
    let known = known.ok_or("the program is forgotten")?;
    assert!(!known.installed && known.files.is_empty());
    Ok(())
}

#[test]
fn an_update_cannot_make_a_game_an_app() -> TestResult {
    let place = Place::new()?;
    place.write(&[quest()?], "type = \"game\"", &[])?;
    assert_eq!(place.refusal()?, None);
    place.write(&[quest()?], "type = \"app\"", &[])?;
    assert_eq!(place.refusal()?, Some(Reason::NotInstalled));
    Ok(())
}

#[test]
fn an_app_keeps_when_it_was_opened_and_no_play_time() -> TestResult {
    for (kind, played) in [("game", 60), ("app", 0)] {
        let place = Place::new()?;
        place.write(&[quest()?], &format!("type = \"{kind}\""), &[])?;
        let program = place.install(&[])?.map_err(|error| format!("{error:?}"))?;
        let player = place.library.create_profile("cat")?.id;
        let ended = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
        let minute = Duration::from_secs(60);
        let library = &place.library;
        let play = library.record_session(&player, &program.id, ended, minute)?;
        let play = play.ok_or("not recorded")?;
        assert_eq!(play.play_time, Duration::from_secs(played), "{kind}");
        assert_eq!(play.last_played, Some(ended), "{kind}");
    }
    Ok(())
}

#[test]
fn an_update_cut_short_is_recorded_at_the_next_start() -> TestResult {
    let place = Place::new()?;
    place.write(&[quest()?], "type = \"game\"", &[])?;
    let game = place.install(&[])?.map_err(|error| format!("{error:?}"))?;
    let Place { dir, library } = place;
    drop(library);
    rename_in(&recipe_of(&game)?)?;
    // The record of what it is can be lost to damage too.
    for lost in ["", "DELETE FROM programs"] {
        rusqlite::Connection::open(dir.path().join("library/library.sqlite"))?
            .execute_batch(lost)?;
        let updated = open(dir.path(), Tar)?.game(&game.id)?.ok_or("no program")?;
        assert_eq!(updated.title, "Example Quest II");
        assert_eq!(updated.added, game.added);
        assert_eq!(updated.program, Some(Kind::Game));
    }
    Ok(())
}

#[test]
fn a_drive_for_games_that_goes_while_its_program_is_unpacked_is_told() -> TestResult {
    let interrupt = Arc::new(Interrupt::new());
    let place = Place::with_unpacker(Unplugs(Arc::clone(&interrupt)))?;
    place.write(&[quest()?], "type = \"game\"", &[])?;
    let (id, root) = (
        GamesDriveId::from_bytes([7; 16]),
        place.dir.path().join("games-drive"),
    );
    fs::create_dir(&root)?;
    let library = &place.library;
    library.add_drive(&id, &File::open(&root)?, "Fast", 1_000)?;
    library.connect_drive(&id, &root, File::open(&root)?)?;
    let installed = library.install_program(
        &place.found()?,
        &BTreeMap::new(),
        hearth_library::Place::Drive(id),
        &interrupt,
        |_| {},
    );
    assert!(matches!(
        installed,
        Err(NotInstalled::Interrupted(Interruption::DriveRemoved))
    ));
    Ok(())
}

/// A program on a drive for games: its updates go there too, its cover is on the console, and
/// it is installed elsewhere only while that drive is away.
#[test]
fn a_program_on_a_drive_is_updated_there() -> TestResult {
    let place = Place::new()?;
    let (id, root) = (
        GamesDriveId::from_bytes([7; 16]),
        place.dir.path().join("games-drive"),
    );
    fs::create_dir(&root)?;
    let connect = || place.library.connect_drive(&id, &root, File::open(&root)?);
    let on_drive = hearth_library::Place::Drive(id);
    place.write(
        &[quest()?],
        "type = \"game\"\ncover = \"cover.png\"\n[[file]]\nid = \"original\"\nlabel = \"Yours\"\n\
         extensions = [\"exa\"]",
        &[("cover.png", 0o644)],
    )?;
    fs::write(place.drive().join("quest.exa"), "original")?;
    let files = [("original", "quest.exa")];
    let away = place.install_at(on_drive, &files)?;
    assert!(matches!(
        away,
        Err(NotInstalled::Interrupted(Interruption::DriveRemoved))
    ));

    assert!(
        place
            .library
            .add_drive(&id, &File::open(&root)?, "Fast", 1_000)?
    );
    assert!(connect()?);
    let old = place
        .install_at(on_drive, &files)?
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(old.place, on_drive);
    assert!(content_of(&old)?.starts_with(&root));
    let cover = old.cover.ok_or("no cover")?;
    assert!(cover.starts_with(place.dir.path().join("library/covers")));
    assert_eq!(fs::read(&cover)?, PNG);

    // What an update cut short left is recorded once the drive is back.
    rename_in(&root.join(format!("games/{}/content/recipe.toml", old.id)))?;
    place.library.disconnect_drive(&id);
    assert!(connect()?);
    let renamed = place.library.game(&old.id)?.ok_or("no program")?;
    assert_eq!(renamed.title, "Example Quest II");
    assert_eq!(
        (renamed.place, renamed.cover),
        (on_drive, Some(cover.clone()))
    );

    // The next version goes where this one is, and shares the player's file with it.
    place.write(
        &[quest()?],
        "type = \"game\"\n[[file]]\nid = \"original\"\nlabel = \"Yours\"\n\
         extensions = [\"exa\"]",
        &[],
    )?;
    let found = place.found()?;
    let known = place
        .library
        .known_program(&found.recipe)?
        .ok_or("the program is not known")?;
    let kept = known
        .files
        .get("original")
        .ok_or("no file of the player's")?;
    let inode = fs::metadata(kept)?.ino();
    let console = hearth_library::Place::Console;
    let sizes = place
        .library
        .install_sizes(&found.recipe, &known.files, console);
    let (asked, _) = sizes.map_err(|error| format!("{error:?}"))?;
    assert_eq!(asked, on_drive);
    let new = place
        .library
        .install_program(&found, &known.files, asked, &Interrupt::new(), |_| {})
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!((new.place, &new.cover), (on_drive, &None));
    assert!(!cover.exists());
    assert_eq!(fs::metadata(kept)?.ino(), inode);

    place.library.disconnect_drive(&id);
    let known = place.library.known_program(&found.recipe)?;
    assert!(known.is_some_and(|known| !known.installed && known.files.is_empty()));
    let here = place
        .install(&files)?
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(here.place, console);
    assert!(connect()?);
    assert_eq!(fs::read_dir(root.join("games"))?.count(), 0);

    // One asked for at a place goes there, even when that of the old version is back.
    let moved = place
        .install_at(on_drive, &files)?
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(moved.place, on_drive);
    let moved = place
        .install_at(console, &files)?
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(moved.place, console);
    assert_eq!(fs::read_dir(root.join("games"))?.count(), 0);
    Ok(())
}

#[test]
fn an_app_image_is_unpacked_even_inside_an_archive() -> TestResult {
    let place = Place::new()?;
    let image = app_image(|root| put(root, "usr/bin/quest", 0o755))?;
    let mut inner = image.clone();
    inner.push(0);
    let parts = [
        Part {
            name: "quest.AppImage",
            bytes: image,
            keys: "kind = \"appimage\"\nunpacked = 100",
        },
        Part {
            name: "quest.tar",
            bytes: tar(|root| fs::write(root.join("quest.AppImage"), inner))?,
            keys: "kind = \"tar\"\nunpacked = 20000\ninner = \"quest.AppImage\"\nroot = \"usr\"\n\
                   into = \"other\"",
        },
    ];
    place.write(&parts, "type = \"game\"", &[])?;
    let game = place.install(&[])?.map_err(|error| format!("{error:?}"))?;
    let program = content_of(&game)?.join("content/program");
    assert_eq!(read(&program, "usr/bin/quest")?, "download");
    assert_eq!(read(&program, "other/bin/quest")?, "download");
    Ok(())
}

#[test]
fn an_installation_stops_and_tells_how_far_it_is() -> TestResult {
    let place = Place::new()?;
    let quest = quest()?;
    let size = quest.bytes.len() as u64;
    place.write(&[quest], "type = \"game\"", &[])?;
    let found = place.found()?;
    let none = BTreeMap::new();

    let mut steps = Vec::new();
    let interrupt = Interrupt::new();
    let stopped = place.library.install_program(
        &found,
        &none,
        hearth_library::Place::Console,
        &interrupt,
        |step| {
            steps.push(step);
            interrupt.stop();
        },
    );
    assert!(matches!(
        stopped,
        Err(NotInstalled::Interrupted(Interruption::Stopped))
    ));
    let copied = InstallProgress::Copying {
        copied: size,
        total: size,
    };
    assert_eq!(steps, [copied]);
    assert!(place.library.games()?.is_empty());
    Ok(())
}

#[test]
fn a_stop_at_the_end_leaves_the_other_version() -> TestResult {
    let place = Place::new()?;
    let list = |keys| Part {
        name: "list.txt",
        bytes: b"list".to_vec(),
        keys,
    };
    place.write(
        &[list("kind = \"file\"\nname = \"old\"")],
        "type = \"game\"",
        &[],
    )?;
    let game = place.install(&[])?.map_err(|error| format!("{error:?}"))?;
    place.write(
        &[list("kind = \"file\"\nname = \"new\"")],
        "type = \"game\"",
        &[],
    )?;
    let interrupt = Interrupt::new();
    let stopped = place.library.install_program(
        &place.found()?,
        &BTreeMap::new(),
        hearth_library::Place::Console,
        &interrupt,
        |step| {
            if step == InstallProgress::Assembling {
                interrupt.stop();
            }
        },
    );
    assert!(matches!(
        stopped,
        Err(NotInstalled::Interrupted(Interruption::Stopped))
    ));
    let content = content_of(&game)?;
    assert_eq!(read(&content, "content/program/old")?, "list");
    Ok(())
}

#[test]
fn a_program_without_a_record_is_recorded_again() -> TestResult {
    let place = Place::new()?;
    place.write(&[quest()?], "type = \"app\"", &[])?;
    let game = place.install(&[])?.map_err(|error| format!("{error:?}"))?;
    let Place { dir, library } = place;
    drop(library);
    fs::remove_file(dir.path().join("library/library.sqlite"))?;
    let again = open(dir.path(), Tar)?.game(&game.id)?.ok_or("no program")?;
    assert_eq!(again.program, Some(Kind::App));
    assert_eq!(again.title, game.title);
    assert_eq!(again.size, game.size);
    Ok(())
}

#[test]
fn a_scan_lists_a_recipe_and_not_its_downloads() -> TestResult {
    let place = Place::new()?;
    let mut zip = tempfile::tempfile()?;
    let mut archive = ZipWriter::new(&mut zip);
    archive.start_file("level.gba", SimpleFileOptions::default())?;
    archive.write_all(b"level")?;
    archive.finish()?;
    let mut bytes = Vec::new();
    zip.seek(SeekFrom::Start(0))?;
    zip.read_to_end(&mut bytes)?;
    fs::write(place.drive().join("game.zip"), &bytes)?;
    let part = Part {
        name: "quest.zip",
        bytes,
        keys: "kind = \"zip\"\nunpacked = 100",
    };
    place.write(&[part], "type = \"game\"", &[])?;
    fs::write(place.drive().join("text.hearth-recipe"), "format = 1")?;

    let contents = place.scan()?;
    let [recipe] = &contents.recipes[..] else {
        return Err("one recipe expected".into());
    };
    let names = ["quest.zip", "game.zip"].map(|name| place.drive().join(name));
    assert_eq!(recipe.parts.downloads, [names]);
    let games: Vec<_> = contents.games.iter().map(|game| game.title()).collect();
    assert_eq!(games, ["level"]);
    let refused: Vec<_> = contents
        .refused
        .iter()
        .map(|refused| (refused.file.file.as_str(), refused.reason))
        .collect();
    assert_eq!(refused, [("text.hearth-recipe", Reason::Damaged)]);

    let without_programs = place.scan_for(&[SystemId::Gba])?;
    assert_eq!(without_programs.recipes, []);
    assert_eq!(without_programs.refused, []);
    Ok(())
}

#[test]
fn what_the_console_has_for_a_recipe_is_told_before_it_is_installed() -> TestResult {
    let place = Place::new()?;
    let list =
        "type = \"game\"\n[[file]]\nid = \"original\"\nlabel = \"A\"\nextensions = [\"gba\"]";
    place.write(&[quest()?], list, &[])?;
    fs::write(place.drive().join("Copper Tide.gba"), "a copy")?;
    let recipe = place.found()?.recipe;
    let alone = place
        .library
        .prospect(&recipe, hearth_library::Place::Console)?;
    assert_eq!((alone.known, alone.offered), (None, vec![Vec::new()]));

    let games = place.scan()?.games;
    let report = place.library.import(
        &games,
        hearth_library::Place::Console,
        &Interrupt::new(),
        |_| {},
    );
    assert_eq!(report.imported.len(), 1, "{report:?}");
    let prospect = place
        .library
        .prospect(&recipe, hearth_library::Place::Console)?;
    let [offered] = prospect.offered.as_slice() else {
        return Err("not one list for the only file".into());
    };
    let [of_game] = offered.as_slice() else {
        return Err(format!("offered: {offered:?}").into());
    };
    assert_eq!(of_game.title, "Copper Tide");
    assert_eq!(fs::read_to_string(&of_game.path)?, "a copy");

    let copy = place.drive().join("Copper Tide.gba");
    let supplied = BTreeMap::from([("original".to_owned(), copy)]);
    let sizes = place
        .library
        .install_sizes(&recipe, &supplied, hearth_library::Place::Console);
    let (_, sizes) = sizes.map_err(|error| format!("{error:?}"))?;
    // What is on the storage of the console is linked.
    assert_eq!(sizes.copied, recipe.downloads[0].size);
    assert_eq!(sizes.room, prospect.sizes.room);
    let without =
        place
            .library
            .install_sizes(&recipe, &BTreeMap::new(), hearth_library::Place::Console);
    assert!(matches!(without, Err(NotInstalled::LacksFile(id)) if id == "original"));

    place
        .install(&[("original", "Copper Tide.gba")])?
        .map_err(|error| format!("{error:?}"))?;
    let known = place
        .library
        .prospect(&recipe, hearth_library::Place::Console)?
        .known
        .ok_or("not known")?;
    assert_eq!((known.revision, known.installed), (1, true));
    let installed = place.library.installed_program(&recipe.id)?;
    assert_eq!(installed.map(|(_, revision)| revision), Some(1));
    assert!(known.files.contains_key("original"));
    Ok(())
}
