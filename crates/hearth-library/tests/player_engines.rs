//! Installing, supplying and removing the engines that the player brings.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write as _;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};

use hearth_games::{Engine, Engines, PlayerEngine, PlayerEngines};
use hearth_library::{
    ENGINE_EXTENSION, EngineData, EngineFiles, FoundEngine, ImportEnd, Interrupt, Interruption,
    Library, NotInstalled, Reason, known_extensions,
};
use tempfile::TempDir;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

type Boxed = Box<dyn std::error::Error>;
type TestResult = Result<(), Boxed>;

const MANIFEST: &str = r#"
format = 1
id = "example-runner"
name = "Example Runner"
control = "none"
import_dir = "user/files"
systems = ["x-example"]
exec = ["{engine_dir}/bin/runner", "{content}"]

[system.x-example]
name = "Example System"
extensions = ["exa"]
"#;

/// A console, and a drive.
struct Place {
    dir: TempDir,
    library: Library,
    shipped: Engines,
}

impl Place {
    fn new() -> Result<Self, Boxed> {
        let dir = tempfile::tempdir()?;
        let manifests = dir.path().join("shipped");
        fs::create_dir(&manifests)?;
        fs::create_dir(dir.path().join("drive"))?;
        fs::write(
            manifests.join("shipped-engine.toml"),
            "systems = [\"gba\"]\nexec = [\"/usr/bin/shipped\", \"{content}\"]\n",
        )?;
        let library = Library::open(dir.path(), &dir.path().join("catalog"), Path::new("disc"))?;
        Ok(Self {
            shipped: Engines::load(&manifests)?,
            library,
            dir,
        })
    }

    fn path(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }

    fn write(&self, name: &str, entries: &[(&str, &str, u32)]) -> TestResult {
        let path = self
            .path("drive")
            .join(name)
            .with_extension(ENGINE_EXTENSION);
        let mut archive = ZipWriter::new(File::create(path)?);
        for (path, content, mode) in entries {
            let options = SimpleFileOptions::default().unix_permissions(*mode);
            archive.start_file(*path, options)?;
            archive.write_all(content.as_bytes())?;
        }
        archive.finish()?;
        Ok(())
    }

    fn found(&self) -> Result<Vec<FoundEngine>, Boxed> {
        let interrupt = Interrupt::new();
        let scanned = self
            .library
            .scan(&[self.path("drive")], &[], &interrupt, |_| {})?;
        let contents = scanned.ok_or("the scan was interrupted")?;
        assert!(contents.games.is_empty() && contents.refused.is_empty());
        Ok(contents.engines)
    }

    /// Why the one engine of the drive is refused.
    fn refusal(&self) -> Result<Option<Reason>, Boxed> {
        let [found] = &self.found()?[..] else {
            return Err("expected one engine".into());
        };
        Ok(found.engine.as_ref().err().copied())
    }

    /// Installs the one engine of the drive.
    fn install(&self, interrupt: &Interrupt) -> Result<Result<Engine, NotInstalled>, Boxed> {
        let found = self.found()?.pop().ok_or("no engine")?;
        let engine = found.engine.map_err(|reason| format!("{reason:?}"))?;
        let installed =
            self.library
                .install_engine(&found.path, &engine, &self.shipped, interrupt, |_, _| {});
        assert_eq!(fs::read_dir(self.path("library/incoming"))?.count(), 0);
        Ok(installed.map(|()| engine))
    }

    /// The ids of the engines that load.
    fn loaded(&self) -> Result<Vec<String>, Boxed> {
        let dirs = self.library.engine_dirs();
        let engines =
            PlayerEngines::load(&dirs, &self.shipped, &known_extensions(), HashMap::new())?;
        assert!(engines.refused().is_empty());
        let ids = engines
            .engines()
            .iter()
            .map(|engine| engine.id().to_owned());
        Ok(ids.collect())
    }

    fn import(&self, engine: &Engine, names: &[&str]) -> Result<EngineFiles, Boxed> {
        let files: Vec<_> = names
            .iter()
            .map(|name| self.path("drive").join(name))
            .collect();
        let interrupt = Interrupt::new();
        Ok(self
            .library
            .import_engine_files(player(engine)?, &files, &interrupt, |_, _| {}))
    }
}

fn player(engine: &Engine) -> Result<&PlayerEngine, Boxed> {
    Ok(engine.player().ok_or("not an engine of the player")?)
}

fn mode(path: &Path) -> Result<u32, Boxed> {
    Ok(fs::metadata(path)?.permissions().mode() & 0o777)
}

const RUNNER: (&str, &str, u32) = ("bin/runner", "first", 0o700);

#[test]
fn an_engine_is_installed_then_replaced() -> TestResult {
    let place = Place::new()?;
    place.write(
        "a file",
        &[
            ("engine.toml", MANIFEST, 0o600),
            RUNNER,
            ("lib/old", "old", 0o666),
        ],
    )?;
    assert_eq!(
        place
            .install(&Interrupt::new())?
            .map_err(|_| "failed")?
            .id(),
        "example-runner"
    );
    let engine = place.path("engines/example-runner");
    assert_eq!(fs::read_to_string(engine.join("bin/runner"))?, "first");
    assert_eq!(mode(&engine)?, 0o755);
    assert_eq!(mode(&engine.join("bin/runner"))?, 0o755);
    assert_eq!(mode(&engine.join("lib/old"))?, 0o644);
    assert_eq!(place.loaded()?, ["example-runner"]);

    let data = place.path("engine-data/example-runner");
    fs::create_dir_all(&data)?;
    fs::write(data.join("state"), "kept")?;
    let next = ("bin/runner", "second", 0o755);
    place.write("a file", &[("engine.toml", MANIFEST, 0o600), next])?;
    assert!(place.install(&Interrupt::new())?.is_ok());
    assert_eq!(fs::read_to_string(engine.join("bin/runner"))?, "second");
    assert!(!engine.join("lib").exists());
    assert_eq!(fs::read_to_string(data.join("state"))?, "kept");
    Ok(())
}

#[test]
fn an_archive_that_cannot_be_installed_is_refused_with_its_reason() -> TestResult {
    let place = Place::new()?;
    let newer = MANIFEST.replace("format = 1", "format = 2");
    let taken = MANIFEST.replace("\"exa\"", "\"gba\"");
    let manifest = ("engine.toml", MANIFEST, 0o644);
    for (entries, reason) in [
        (&[RUNNER][..], Reason::Damaged),
        (
            &[("engine.toml", &newer, 0o644), RUNNER],
            Reason::NeedsNewerHearth,
        ),
        (
            &[("engine.toml", &taken, 0o644), RUNNER],
            Reason::NotRecognised,
        ),
        (&[manifest], Reason::NotRecognised),
        (
            &[manifest, ("bin/runner", "", 0o644)],
            Reason::NotRecognised,
        ),
        (
            &[manifest, RUNNER, ("BIN/other", "", 0o644)],
            Reason::Damaged,
        ),
        (
            &[manifest, RUNNER, ("../other", "", 0o644)],
            Reason::Damaged,
        ),
    ] {
        place.write("engine", entries)?;
        assert_eq!(place.refusal()?, Some(reason), "{entries:?}");
    }
    Ok(())
}

#[test]
fn a_link_in_an_archive_is_refused() -> TestResult {
    let place = Place::new()?;
    let path = place.path("drive/engine").with_extension(ENGINE_EXTENSION);
    let mut archive = ZipWriter::new(File::create(path)?);
    let options = SimpleFileOptions::default().unix_permissions(0o755);
    archive.start_file("engine.toml", options)?;
    archive.write_all(MANIFEST.as_bytes())?;
    archive.start_file("bin/runner", options)?;
    archive.add_symlink("lib", "/etc", options)?;
    archive.finish()?;
    assert_eq!(place.refusal()?, Some(Reason::Damaged));
    Ok(())
}

#[test]
fn a_name_that_is_not_utf_8_is_refused() -> TestResult {
    let place = Place::new()?;
    let library = ("lib/a-name", "", 0o644);
    place.write(
        "engine",
        &[("engine.toml", MANIFEST, 0o644), RUNNER, library],
    )?;
    assert_eq!(place.refusal()?, None);
    let path = place.path("drive/engine").with_extension(ENGINE_EXTENSION);
    let mut bytes = fs::read(&path)?;
    while let Some(at) = bytes.windows(6).position(|window| window == b"a-name") {
        bytes[at] = 0xff;
    }
    fs::write(&path, bytes)?;
    assert_eq!(place.refusal()?, Some(Reason::Damaged));
    Ok(())
}

#[test]
fn files_after_the_drive_went_are_not_blamed() -> TestResult {
    let place = Place::new()?;
    place.write("engine", &[("engine.toml", MANIFEST, 0o644), RUNNER])?;
    let engine = place.install(&Interrupt::new())?.map_err(|_| "failed")?;
    fs::write(place.path("drive/one"), "one")?;
    let report = place.import(&engine, &["one", "gone", "gone too"])?;
    assert_eq!(
        report.end,
        ImportEnd::Interrupted(Interruption::DriveRemoved)
    );
    assert_eq!((report.copied, report.not_copied.len()), (1, 0));
    Ok(())
}

#[test]
fn a_damaged_file_leaves_the_engine_already_installed() -> TestResult {
    let place = Place::new()?;
    place.write("engine", &[("engine.toml", MANIFEST, 0o644), RUNNER])?;
    assert!(place.install(&Interrupt::new())?.is_ok());

    let path = place.path("drive/engine").with_extension(ENGINE_EXTENSION);
    let mut archive = ZipWriter::new(File::create(&path)?);
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .unix_permissions(0o755);
    archive.start_file("engine.toml", options)?;
    archive.write_all(MANIFEST.as_bytes())?;
    archive.start_file("bin/runner", options)?;
    archive.write_all(b"the content")?;
    archive.finish()?;
    let mut bytes = fs::read(&path)?;
    let content = b"the content";
    let at = bytes
        .windows(content.len())
        .position(|window| window == content)
        .ok_or("the content is not stored")?;
    bytes[at] ^= 1;
    fs::write(&path, bytes)?;

    let installed = place.install(&Interrupt::new())?;
    assert!(matches!(
        installed,
        Err(NotInstalled::Failed(Reason::Damaged))
    ));
    let runner = place.path("engines/example-runner/bin/runner");
    assert_eq!(fs::read_to_string(runner)?, "first");
    Ok(())
}

#[test]
fn an_engine_of_hearth_is_not_replaced() -> TestResult {
    let place = Place::new()?;
    let manifest = MANIFEST.replace("example-runner", "shipped-engine");
    place.write("engine", &[("engine.toml", &manifest, 0o644), RUNNER])?;
    let installed = place.install(&Interrupt::new())?;
    assert!(matches!(
        installed,
        Err(NotInstalled::Failed(Reason::NotRecognised))
    ));
    assert!(place.loaded()?.is_empty());
    Ok(())
}

#[test]
fn an_installation_that_is_stopped_leaves_nothing() -> TestResult {
    let place = Place::new()?;
    place.write("engine", &[("engine.toml", MANIFEST, 0o644), RUNNER])?;
    let interrupt = Interrupt::new();
    interrupt.stop();
    let installed = place.install(&interrupt)?;
    assert!(matches!(
        installed,
        Err(NotInstalled::Interrupted(Interruption::Stopped))
    ));

    let at_the_end = Interrupt::new();
    let found = place.found()?.pop().ok_or("no engine")?;
    let engine = found.engine.map_err(|reason| format!("{reason:?}"))?;
    let progress = |copied, total| {
        if copied == total {
            at_the_end.stop();
        }
    };
    let installed =
        place
            .library
            .install_engine(&found.path, &engine, &place.shipped, &at_the_end, progress);
    assert!(matches!(
        installed,
        Err(NotInstalled::Interrupted(Interruption::Stopped))
    ));
    assert!(place.loaded()?.is_empty());
    Ok(())
}

#[test]
fn the_player_s_files_go_where_the_engine_wants_them() -> TestResult {
    let place = Place::new()?;
    place.write("engine", &[("engine.toml", MANIFEST, 0o644), RUNNER])?;
    let engine = place.install(&Interrupt::new())?.map_err(|_| "failed")?;
    for name in ["one", "two", "directory", "link"] {
        fs::write(place.path("drive").join(name), name)?;
    }
    fs::create_dir(place.path("drive/folder"))?;
    symlink(place.path("outside"), place.path("drive/shortcut"))?;
    let directory = place.path("engine-data/example-runner/user/files");
    fs::create_dir_all(directory.join("directory"))?;
    fs::write(directory.join("one"), "earlier")?;
    fs::write(place.path("outside"), "untouched")?;
    symlink(place.path("outside"), directory.join("link"))?;

    let report = place.import(
        &engine,
        &["one", "two", "directory", "link", "folder", "shortcut"],
    )?;
    assert_eq!(report.copied, 2);
    assert_eq!(report.end, ImportEnd::Completed);
    let reasons: Vec<_> = report.not_copied.iter().map(|file| file.reason).collect();
    assert_eq!(
        reasons,
        [
            Reason::NotCopied,
            Reason::NotCopied,
            Reason::NotRecognised,
            Reason::NotRecognised
        ]
    );
    assert!(!directory.join("shortcut").exists());
    assert_eq!(fs::read_to_string(directory.join("one"))?, "one");
    assert_eq!(fs::read_to_string(directory.join("two"))?, "two");
    assert_eq!(fs::read_to_string(place.path("outside"))?, "untouched");
    Ok(())
}

#[test]
fn files_do_not_follow_a_link_that_the_engine_left() -> TestResult {
    let place = Place::new()?;
    place.write("engine", &[("engine.toml", MANIFEST, 0o644), RUNNER])?;
    let engine = place.install(&Interrupt::new())?.map_err(|_| "failed")?;
    fs::write(place.path("drive/one"), "one")?;
    let data = place.path("engine-data/example-runner");
    fs::create_dir_all(&data)?;
    fs::create_dir_all(place.path("outside/files"))?;
    symlink(place.path("outside"), data.join("user"))?;
    let report = place.import(&engine, &["one"])?;
    assert_eq!((report.copied, report.not_copied.len()), (0, 1));
    assert_eq!(fs::read_dir(place.path("outside/files"))?.count(), 0);
    Ok(())
}

#[test]
fn an_engine_is_removed_with_its_cache_and_its_data_only_if_asked() -> TestResult {
    let place = Place::new()?;
    let cache = place.path("cache/example-runner");
    let data = place.path("engine-data/example-runner");
    place.write("engine", &[("engine.toml", MANIFEST, 0o644), RUNNER])?;
    for (choice, data_stays) in [(EngineData::Kept, true), (EngineData::Deleted, false)] {
        assert!(place.install(&Interrupt::new())?.is_ok());
        fs::create_dir_all(&cache)?;
        fs::create_dir_all(&data)?;
        place
            .library
            .remove_engine("example-runner", &cache, choice)?;
        assert!(place.loaded()?.is_empty());
        assert!(!cache.exists());
        assert_eq!(data.exists(), data_stays);
        assert_eq!(fs::read_dir(place.path("library/incoming"))?.count(), 0);
        place
            .library
            .remove_engine("example-runner", &cache, choice)?;
    }
    Ok(())
}
