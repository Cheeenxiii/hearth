//! The list of Hearth's own apps: signed with a key made for the test, as the image ships it
//! and as a drive or the network brings a newer one.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use hearth_library::{FetchFailed, Fetcher, HearthApps, ListError, LookError, Standing};
use sha2::{Digest as _, Sha256};
use tempfile::TempDir;

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Result<T, E = Box<dyn std::error::Error>> = std::result::Result<T, E>;

/// An image with a list, a console and a drive.
struct Bench {
    dir: TempDir,
}

impl Bench {
    fn new() -> Result<Self> {
        let bench = Self {
            dir: tempfile::tempdir()?,
        };
        bench.make_key("key", "keyring.pgp")?;
        Ok(bench)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn gpg(&self, key: &str, arguments: &[&str]) -> TestResult {
        let output = Command::new("gpg")
            .args(["--batch", "--quiet", "--homedir"])
            .arg(self.path(key))
            .args(arguments)
            .current_dir(self.dir.path())
            .output()?;
        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).into())
        }
    }

    /// Makes the directory of a key.
    fn make_dir(&self, key: &str) -> std::io::Result<()> {
        use std::os::unix::fs::DirBuilderExt as _;
        fs::DirBuilder::new().mode(0o700).create(self.path(key))
    }

    fn make_key(&self, key: &str, keyring: &str) -> TestResult {
        self.make_dir(key)?;
        let options = ["--passphrase", "", "--quick-generate-key", "Test"];
        self.gpg(key, &[&options[..], &["ed25519", "sign", "never"]].concat())?;
        self.gpg(key, &["--export", "--output", keyring])
    }

    /// Publishes in the directory `at` the list `number`, signed with `key`, of the app
    /// `hearth-films` whose recipe has this content. Gives the file of the recipe.
    fn publish(&self, at: &str, number: u64, recipe: &str, key: &str) -> Result<PathBuf> {
        let dir = self.path(at);
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        fs::create_dir(&dir)?;
        let sha256: String = Sha256::digest(recipe)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        fs::write(
            dir.join("index.toml"),
            format!(
                "format = 1\nname = \"Hearth\"\nnumber = {number}\n\n[[recipe]]\n\
                 id = \"hearth-films\"\ntitle = \"Films\"\ntype = \"app\"\nrevision = {number}\n\
                 file = \"films.hearth-recipe\"\nsize = {}\nsha256 = \"{sha256}\"\n",
                recipe.len()
            ),
        )?;
        self.sign(at, key)?;
        let file = dir.join("films.hearth-recipe");
        fs::write(&file, recipe)?;
        Ok(file)
    }

    fn sign(&self, at: &str, key: &str) -> TestResult {
        let (list, signature) = (format!("{at}/index.toml"), format!("{at}/index.toml.gpg"));
        self.gpg(
            key,
            &["--yes", "--detach-sign", "--output", &signature, &list],
        )
    }

    fn try_open(&self) -> Result<Option<HearthApps>, ListError> {
        HearthApps::open(
            &self.path("image"),
            &self.path("keyring.pgp"),
            &self.path("console"),
        )
    }

    fn open(&self) -> Result<HearthApps> {
        self.try_open()?.ok_or_else(|| "no list".into())
    }
}

/// The revision of the only app, and the content of its recipe if the console has it.
fn offered(apps: &HearthApps) -> Result<(u64, Option<String>)> {
    let [app] = apps.apps() else {
        return Err("one app".into());
    };
    let recipe = apps.recipe(app).map(fs::read_to_string).transpose()?;
    Ok((app.revision, recipe))
}

fn has(revision: u64, recipe: &str) -> (u64, Option<String>) {
    (revision, Some(recipe.to_owned()))
}

#[test]
fn a_console_without_a_network_or_a_drive_has_the_apps_of_its_image() -> TestResult {
    let bench = Bench::new()?;
    fs::create_dir(bench.path("image"))?;
    assert!(bench.try_open()?.is_none());

    bench.publish("image", 3, "three", "key")?;
    assert_eq!(offered(&bench.open()?)?, has(3, "three"));

    fs::write(bench.path("image/index.toml.gpg"), "")?;
    assert!(matches!(bench.try_open(), Err(ListError::Signature(_))));
    Ok(())
}

#[test]
fn the_newest_list_stays_after_a_restart_until_the_image_has_a_newer_one() -> TestResult {
    let bench = Bench::new()?;
    bench.publish("image", 3, "three", "key")?;
    let recipe = bench.publish("drive", 5, "five", "key")?;
    let elsewhere = bench.path("elsewhere");
    fs::rename(&recipe, &elsewhere)?;
    let mut apps = bench.open()?;
    assert!(apps.take_list(&bench.path("drive"))?);
    assert_eq!(offered(&apps)?, (5, None));
    fs::rename(&elsewhere, &recipe)?;
    assert!(!apps.take_list(&bench.path("drive"))?);
    assert_eq!(offered(&apps)?, has(5, "five"));
    let Standing::Listed(kept) = apps.look_at(&recipe)? else {
        return Err("a recipe of the list".into());
    };
    assert!(kept.starts_with(bench.path("console")));
    fs::remove_dir_all(bench.path("drive"))?;
    assert_eq!(offered(&bench.open()?)?, has(5, "five"));

    bench.publish("image", 6, "six", "key")?;
    assert_eq!(offered(&bench.open()?)?, has(6, "six"));
    assert!(!kept.exists());
    assert_eq!(fs::read_dir(bench.path("console/lists"))?.count(), 0);
    Ok(())
}

#[test]
fn a_recipe_on_a_drive_is_hearths_by_a_list_of_hearths() -> TestResult {
    let bench = Bench::new()?;
    bench.publish("image", 3, "three", "key")?;
    let mut apps = bench.open()?;

    let same = bench.path("same.hearth-recipe");
    fs::write(&same, "three")?;
    assert!(matches!(apps.look_at(&same)?, Standing::Listed(_)));
    let other = bench.path("other.hearth-recipe");
    fs::write(&other, "other")?;
    assert_eq!(apps.look_at(&other)?, Standing::NotHearths);

    let old = bench.publish("old", 2, "two", "key")?;
    assert_eq!(apps.look_at(&old)?, Standing::Outdated);
    assert_eq!(offered(&apps)?, has(3, "three"));

    let new = bench.publish("new", 4, "four", "key")?;
    assert!(matches!(apps.look_at(&new)?, Standing::Listed(_)));
    assert_eq!(offered(&apps)?, has(4, "four"));

    let newer = bench.publish("newer", 5, "five", "key")?;
    fs::write(&newer, "four")?;
    assert_eq!(apps.look_at(&newer)?, Standing::Outdated);
    assert_eq!(offered(&apps)?, (5, None));

    assert_eq!(apps.look_at(&same)?, Standing::Outdated);

    fs::write(&new, "changed")?;
    assert_eq!(apps.look_at(&new)?, Standing::NotHearths);
    Ok(())
}

#[test]
fn a_list_without_a_good_signature_changes_nothing() -> TestResult {
    let bench = Bench::new()?;
    bench.make_key("stranger", "stranger.pgp")?;
    bench.publish("image", 3, "three", "key")?;
    let mut apps = bench.open()?;

    let recipe = bench.publish("drive", 9, "nine", "stranger")?;
    let refused = |result| matches!(result, Err(ListError::Signature(_)));
    assert!(refused(apps.take_list(&bench.path("drive"))));
    assert_eq!(apps.look_at(&recipe)?, Standing::NotHearths);

    bench.publish("drive", 4, "four", "key")?;
    let list = bench.path("drive/index.toml");
    let changed = fs::read_to_string(&list)?.replace("number = 4", "number = 9");
    fs::write(&list, changed)?;
    assert!(refused(apps.take_list(&bench.path("drive"))));

    fs::remove_file(bench.path("drive/index.toml.gpg"))?;
    let taken = apps.take_list(&bench.path("drive"));
    assert!(matches!(taken, Err(ListError::Unreadable(_))));
    assert_eq!(offered(&apps)?, has(3, "three"));
    assert_eq!(offered(&bench.open()?)?, has(3, "three"));
    Ok(())
}

#[test]
fn a_signed_index_that_is_no_list_of_hearths_is_refused() -> TestResult {
    let bench = Bench::new()?;
    bench.publish("image", 3, "three", "key")?;
    let mut apps = bench.open()?;
    fs::create_dir(bench.path("drive"))?;
    fs::write(
        bench.path("drive/index.toml"),
        "format = 1\nname = \"Example\"\n",
    )?;
    bench.sign("drive", "key")?;
    let taken = apps.take_list(&bench.path("drive"));
    assert!(matches!(taken, Err(ListError::NoNumber)));
    Ok(())
}

#[test]
fn a_kept_list_of_a_key_that_the_image_lost_is_left() -> TestResult {
    let bench = Bench::new()?;
    bench.publish("image", 3, "three", "key")?;
    bench.publish("drive", 9, "nine", "key")?;
    assert!(bench.open()?.take_list(&bench.path("drive"))?);

    fs::remove_file(bench.path("keyring.pgp"))?;
    bench.make_key("new-key", "keyring.pgp")?;
    bench.publish("image", 4, "four", "new-key")?;
    let mut apps = bench.open()?;
    assert_eq!(offered(&apps)?, has(4, "four"));
    bench.publish("drive", 9, "new nine", "new-key")?;
    assert!(apps.take_list(&bench.path("drive"))?);
    assert_eq!(offered(&bench.open()?)?, has(9, "new nine"));
    Ok(())
}

#[test]
fn a_kept_list_that_cannot_be_checked_once_is_not_lost() -> TestResult {
    let bench = Bench::new()?;
    bench.publish("image", 3, "three", "key")?;
    bench.publish("drive", 9, "nine", "key")?;
    assert!(bench.open()?.take_list(&bench.path("drive"))?);

    let signature = bench.path("console/lists/9/index.toml.gpg");
    let away = bench.path("away");
    fs::rename(&signature, &away)?;
    let mut apps = bench.open()?;
    assert_eq!(offered(&apps)?, has(3, "three"));
    bench.publish("drive", 5, "five", "key")?;
    assert!(apps.take_list(&bench.path("drive"))?);
    fs::rename(&away, &signature)?;
    assert_eq!(offered(&bench.open()?)?.0, 9);
    Ok(())
}

#[test]
fn a_clock_behind_the_key_does_not_matter() -> TestResult {
    let bench = Bench::new()?;
    let options = ["--faked-system-time", "20400101T000000", "--passphrase", ""];
    let key = ["--quick-generate-key", "Later", "ed25519", "sign", "never"];
    fs::remove_file(bench.path("keyring.pgp"))?;
    bench.make_dir("later")?;
    bench.gpg("later", &[&options[..], &key[..]].concat())?;
    bench.gpg("later", &["--export", "--output", "keyring.pgp"])?;
    bench.publish("image", 3, "three", "key")?;
    fs::remove_file(bench.path("image/index.toml.gpg"))?;
    let sign = ["--detach-sign", "--output", "image/index.toml.gpg"];
    let list = ["image/index.toml"];
    bench.gpg("later", &[&options[..2], &sign[..], &list[..]].concat())?;
    assert_eq!(offered(&bench.open()?)?, has(3, "three"));
    Ok(())
}

#[test]
fn what_a_power_cut_left_is_cleared() -> TestResult {
    let bench = Bench::new()?;
    bench.publish("image", 3, "three", "key")?;
    drop(bench.open()?);
    fs::create_dir(bench.path("console/incoming"))?;
    fs::write(bench.path("console/incoming/index.toml"), "for")?;
    drop(bench.open()?);
    assert!(!Path::exists(&bench.path("console/incoming")));
    Ok(())
}

#[test]
fn a_damaged_recipe_is_replaced() -> TestResult {
    let bench = Bench::new()?;
    bench.publish("image", 3, "three", "key")?;
    let recipe = bench.publish("drive", 5, "five", "key")?;
    let mut apps = bench.open()?;
    let Standing::Listed(kept) = apps.look_at(&recipe)? else {
        return Err("a recipe of the list".into());
    };
    fs::write(kept, "f")?;
    assert_eq!(offered(&apps)?, (5, None));
    apps.take_list(&bench.path("drive"))?;
    assert_eq!(offered(&apps)?, has(5, "five"));
    Ok(())
}

#[test]
fn a_newer_list_is_told_even_when_its_recipes_cannot_be_kept() -> TestResult {
    let bench = Bench::new()?;
    bench.publish("image", 3, "three", "key")?;
    bench.publish("drive", 5, "five", "key")?;
    let mut apps = bench.open()?;
    fs::remove_dir(bench.path("console/recipes"))?;
    assert!(apps.take_list(&bench.path("drive"))?);
    assert_eq!(offered(&apps)?, (5, None));
    Ok(())
}

#[test]
fn a_recipe_beside_something_else_than_a_list_is_not_hearths() -> TestResult {
    let bench = Bench::new()?;
    bench.publish("image", 3, "three", "key")?;
    let mut apps = bench.open()?;
    let recipe = bench.publish("drive", 4, "four", "key")?;
    let list = bench.path("drive/index.toml");
    fs::write(&list, "#".repeat(2 * 1024 * 1024))?;
    assert_eq!(apps.look_at(&recipe)?, Standing::NotHearths);
    fs::remove_file(&list)?;
    fs::create_dir(&list)?;
    assert_eq!(apps.look_at(&recipe)?, Standing::NotHearths);
    fs::remove_dir(&list)?;
    std::os::unix::fs::symlink("index.toml", &list)?;
    assert_eq!(apps.look_at(&recipe)?, Standing::NotHearths);

    fs::remove_dir_all(bench.path("console"))?;
    bench.publish("drive", 4, "four", "key")?;
    assert!(matches!(apps.look_at(&recipe), Err(ListError::Io(_))));
    Ok(())
}

/// Stands for a web server that has the files of a directory.
struct Server(PathBuf);

const ADDRESS: &str = "https://example.org/latest";

impl Fetcher for Server {
    fn fetch(
        &self,
        url: &str,
        file: &Path,
        limit: u64,
        is_stopped: &dyn Fn() -> bool,
    ) -> std::result::Result<(), FetchFailed> {
        if is_stopped() {
            return Err(FetchFailed::Stopped);
        }
        let name = url.strip_prefix(ADDRESS).ok_or(FetchFailed::Unreachable)?;
        let served = fs::read(self.0.join(name.trim_start_matches('/')));
        let served = served.map_err(|_| FetchFailed::NotGiven)?;
        if served.len() as u64 > limit {
            return Err(FetchFailed::NotGiven);
        }
        fs::write(file, served).map_err(|_| FetchFailed::Failed)
    }
}

#[test]
fn a_newer_list_comes_from_a_server_with_its_recipes() -> TestResult {
    let bench = Bench::new()?;
    bench.publish("image", 3, "three", "key")?;
    let recipe = bench.publish("server", 5, "five", "key")?;
    let server = Server(bench.path("server"));
    let apps = Mutex::new(bench.open()?);
    let look = || HearthApps::look_online(&apps, ADDRESS, &server, &|| false);
    let now = || offered(&*apps.lock().map_err(|_| "poisoned")?);

    let stopped = HearthApps::look_online(&apps, ADDRESS, &server, &|| true);
    assert!(matches!(
        stopped,
        Err(LookError::Fetch(FetchFailed::Stopped))
    ));

    fs::write(&recipe, "fake")?;
    assert!(look()?);
    assert_eq!(now()?, (5, None));
    fs::write(&recipe, "five")?;
    assert!(!look()?);
    assert_eq!(now()?, has(5, "five"));

    bench.publish("server", 4, "four", "key")?;
    assert!(!look()?);
    assert_eq!(now()?, has(5, "five"));
    fs::remove_file(bench.path("server/index.toml"))?;
    assert!(matches!(
        look(),
        Err(LookError::Fetch(FetchFailed::NotGiven))
    ));
    assert!(!bench.path("console/online").exists());
    assert_eq!(offered(&bench.open()?)?, has(5, "five"));
    Ok(())
}
