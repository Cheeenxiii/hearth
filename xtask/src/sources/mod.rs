//! Publishes the sources of what Hearth's images contain (`cargo xtask sources`), as ADR 0074
//! describes: those of the packages, by the recipes they were built from, and those of what
//! Hearth builds or brings itself.
//!
//! Each component is one archive in the registry, kept from one publication to the next, so
//! only what is new is fetched.

mod checkout;
mod fetch;
mod packages;
mod parts;
mod recipe;
mod registry;

use std::collections::BTreeMap;
use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::thread;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

use self::fetch::Fetcher;
use self::parts::{Crates, Hearth, Pinned};
use self::recipe::{Package, Recipes};
use self::registry::{Layer, Registry};
use crate::{recreate_dir, repo_root, run_command};

/// The tag that holds the components of `main`, from which the next publication takes those
/// that have not changed.
const LATEST: &str = "main";

/// How the titles of the archives end.
const EXTENSION: &str = ".tar.zst";

/// The way the archives are made. A change to what they hold raises it, and all are made again.
const METHOD: u32 = 1;

/// Sources fetched at a time.
const WORKERS: usize = 6;

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    task: Task,
}

#[derive(clap::Subcommand)]
enum Task {
    /// List the packages of the image for this processor, build packages left out.
    List {
        /// The file to write.
        output: PathBuf,
    },
    /// Fetch the sources that the registry does not have yet, and publish them with the others.
    Publish(PublishArgs),
}

#[derive(clap::Args)]
struct PublishArgs {
    /// What `list` wrote, for each processor.
    #[arg(required = true)]
    lists: Vec<PathBuf>,
    /// The repository of the registry, as `ghcr.io/owner/name/sources`.
    #[arg(long)]
    repository: String,
    /// The account that publishes. Without one the registry is only read.
    #[arg(long, requires = "password_stdin")]
    user: Option<String>,
    /// Read its password from the standard input, which the programs started here do not see.
    #[arg(long, requires = "user")]
    password_stdin: bool,
    /// A version to publish them for, beside `main`. It is only given once nothing is missing.
    #[arg(long)]
    release: Option<String>,
    /// Fetch what is missing and publish nothing.
    #[arg(long, conflicts_with = "release")]
    dry_run: bool,
}

pub fn run(args: &Args) -> Result<()> {
    match &args.task {
        Task::List { output } => packages::list(&repo_root(), output),
        Task::Publish(args) => publish(args),
    }
}

/// `sources.toml`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exceptions {
    /// The parts of `parts.toml` whose sources are elsewhere, and where.
    parts: BTreeMap<String, String>,
    /// The files to take for sources whose own address no longer answers.
    moved: BTreeMap<String, Moved>,
    proton: Proton,
}

impl Exceptions {
    fn read(root: &Path) -> Result<Self> {
        let file = root.join("sources.toml");
        let text = fs::read_to_string(&file)
            .with_context(|| format!("failed to read {}", file.display()))?;
        toml::from_str(&text).with_context(|| format!("{} is not valid", file.display()))
    }
}

/// Where the content of a source still is.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Moved {
    address: String,
    sha256: String,
}

/// What the recipe of Proton does not say of its sources.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Proton {
    /// The directories of the submodules that nothing in the image is built from.
    unused: Vec<String>,
    /// The starts of the addresses of the files that the image does without.
    left_out: Vec<String>,
    built: Vec<Built>,
}

/// Files that come already built, and the sources published beside them.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Built {
    /// The start of their addresses.
    address: String,
    /// The ends of their addresses, and what the address of the sources has there.
    files: Vec<String>,
    sources: String,
}

/// What one archive holds.
enum Component {
    Package(Package),
    Pinned(Pinned),
    Hearth(Hearth),
    Crates(Crates),
}

impl Component {
    /// Its name in the registry. Another version has another name.
    fn title(&self) -> String {
        match self {
            Self::Package(package) => package.title(),
            Self::Pinned(part) => part.title(),
            Self::Hearth(hearth) => hearth.title(),
            Self::Crates(crates) => crates.title(),
        }
    }

    /// What else its content depends on. An archive made from anything else is made again.
    fn inputs(&self, exceptions: &Exceptions) -> Result<String> {
        let more = match self {
            Self::Package(package) if package.is_proton() => format!(
                "{} {}",
                package.commit(),
                serde_json::to_string(&exceptions.proton)?
            ),
            Self::Package(package) => package.commit().to_owned(),
            Self::Pinned(part) if part.submodules => "with its submodules".to_owned(),
            Self::Pinned(_) | Self::Hearth(_) | Self::Crates(_) => String::new(),
        };
        Ok(format!("{METHOD} {more}").trim_end().to_owned())
    }
}

fn publish(args: &PublishArgs) -> Result<()> {
    let root = repo_root();
    let exceptions = Exceptions::read(&root)?;

    let out = root.join("out/sources");
    recreate_dir(&out)?;
    let work = work_dir(&out)?;
    let recipes = Recipes::new(work.path().join("recipes"))?;
    let (pinned, proton) = parts::read(&root, &exceptions.parts)?;
    let mut components = vec![
        Component::Hearth(Hearth::new(&root)?),
        Component::Crates(Crates::new(&root)?),
        Component::Package(proton),
    ];
    components.extend(pinned.into_iter().map(Component::Pinned));
    for list in &args.lists {
        let list = packages::read(list)?;
        components.extend(
            list.packages
                .into_iter()
                .map(|built| Component::Package(recipes.locate(list.distribution, built))),
        );
    }
    // Both processors, and packages built together, have components in common.
    let components: BTreeMap<String, Component> = components
        .into_iter()
        .map(|component| (component.title(), component))
        .collect();
    let mut wanted = Vec::new();
    for (title, component) in &components {
        wanted.push((title.as_str(), component.inputs(&exceptions)?, component));
    }

    let registry = Registry::open(&args.repository, account(args)?)?;
    let published = registry.layers(LATEST)?;
    let mut kept = Vec::new();
    let mut missing = Vec::new();
    for want in &wanted {
        match published.get(want.0) {
            Some(layer) if layer.inputs() == want.1 => kept.push(layer.clone()),
            _ => missing.push(want),
        }
    }
    println!(
        "{} components, {} to fetch",
        components.len(),
        missing.len()
    );

    let collector = Collector {
        exceptions: &exceptions,
        fetcher: Fetcher::new(&exceptions),
        root: &root,
        recipes: &recipes,
        registry: &registry,
        work: work.path(),
        dry_run: args.dry_run,
    };
    let (added, failed) = collector.collect(&missing);

    let mut layers = kept;
    layers.extend(added);
    layers.sort_by(|one, other| one.title().cmp(other.title()));
    if !args.dry_run && !layers.is_empty() {
        // What was fetched stays, even beside failures: the next run has only these left.
        registry.publish(LATEST, &layers)?;
    }
    if !failed.is_empty() {
        bail!("without their sources: {}", failed.join(", "));
    }
    if let Some(version) = &args.release {
        registry.publish(version, &layers)?;
        registry.check_public(version)?;
    }
    Ok(())
}

fn account(args: &PublishArgs) -> Result<Option<(String, String)>> {
    let Some(user) = &args.user else {
        return Ok(None);
    };
    let password = io::read_to_string(io::stdin())?;
    ensure!(!password.trim().is_empty(), "the password is empty");
    Ok(Some((user.clone(), password.trim().to_owned())))
}

struct Collector<'a> {
    exceptions: &'a Exceptions,
    fetcher: Fetcher<'a>,
    root: &'a Path,
    recipes: &'a Recipes,
    registry: &'a Registry,
    work: &'a Path,
    dry_run: bool,
}

impl Collector<'_> {
    /// Fetches and uploads `components`, and returns them with the names of those that failed.
    fn collect(&self, components: &[&(&str, String, &Component)]) -> (Vec<Layer>, Vec<String>) {
        let waiting = Mutex::new(components.iter());
        let done = Mutex::new((Vec::new(), Vec::new()));
        thread::scope(|scope| {
            for _ in 0..WORKERS {
                scope.spawn(|| {
                    loop {
                        let Some((title, inputs, component)) = lock(&waiting).next() else {
                            break;
                        };
                        match self.component(component, title, inputs) {
                            Ok(layer) => {
                                println!("{title}: {} bytes", layer.size());
                                lock(&done).0.push(layer);
                            }
                            Err(err) => {
                                eprintln!("{title}: {err:#}");
                                lock(&done).1.push((*title).to_owned());
                            }
                        }
                    }
                });
            }
        });
        let (layers, mut failed) = done
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        failed.sort();
        (layers, failed)
    }

    fn component(&self, component: &Component, title: &str, inputs: &str) -> Result<Layer> {
        let work = work_dir(self.work)?;
        let name = title.rsplit('/').next().unwrap_or(title);
        let name = name.strip_suffix(EXTENSION).unwrap_or(name);
        let content = work.path().join(name);
        fs::create_dir(&content)?;
        match component {
            Component::Package(package) => {
                let sources = self.recipes.copy(package, &content, work.path())?;
                let proton = package.is_proton().then_some(&self.exceptions.proton);
                self.fetcher
                    .fetch(&sources, proton, &content, work.path())?;
            }
            Component::Pinned(part) => part.copy(&content, work.path())?,
            Component::Hearth(hearth) => hearth.copy(self.root, &content)?,
            Component::Crates(_) => parts::vendor(self.root, &content)?,
        }
        let archive = work.path().join("archive");
        pack(&content, &archive)?;
        fs::remove_dir_all(&content)?;
        let layer = Layer::new(title, inputs, &archive)?;
        if !self.dry_run {
            self.registry.upload(&layer, &archive)?;
        }
        Ok(layer)
    }
}

/// `program`, stopped if it has not finished after half an hour: a server can stop answering.
fn limited(program: &str) -> Command {
    let mut command = Command::new("timeout");
    command.args(["30m", program]);
    command
}

/// A directory for files on the way, which the user that reads the recipes can enter.
fn work_dir(parent: &Path) -> Result<TempDir> {
    Ok(tempfile::Builder::new()
        .permissions(Permissions::from_mode(0o755))
        .tempdir_in(parent)?)
}

/// Compresses `directory` into `archive`, the same way at each run.
fn pack(directory: &Path, archive: &Path) -> Result<()> {
    let (Some(parent), Some(name)) = (directory.parent(), directory.file_name()) else {
        bail!("{} has no name", directory.display());
    };
    run_command(
        Command::new("tar")
            .args(["--create", "--sort=name", "--mtime=@0", "--owner=0"])
            .args([
                "--group=0",
                "--numeric-owner",
                "--use-compress-program=zstd -10 -T0",
            ])
            .arg("--file")
            .arg(archive)
            .arg("--directory")
            .arg(parent)
            .arg(name),
    )
}

/// A thread that panics leaves nothing half-written behind these locks.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
