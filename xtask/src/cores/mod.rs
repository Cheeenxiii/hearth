//! `cargo xtask cores`: checks and builds the libretro cores of `cores/`
//! ([ADR 0022](../../../docs/adr/0022-libretro-cores.md)).

mod build;
pub mod compiled;
pub mod libraries;
mod linked;
mod recipe;

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use clap::Subcommand;
use hearth_games::{Engine, SystemId};

use crate::repo_root;
use recipe::Recipe;
pub use recipe::is_full_commit;

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check every recipe and engine manifest.
    Check,
    /// Install the cores, fetching and building those not built yet.
    Build(build::Args),
}

pub fn run(args: &Args) -> Result<()> {
    let cores = all(&repo_root())?;
    match &args.command {
        Command::Check => {
            for core in &cores {
                core.component.warn_of_unverified("cores");
            }
            println!("{} cores checked", cores.len());
            Ok(())
        }
        Command::Build(args) => build::run(args, &cores),
    }
}

/// Every core of the repository at `root`, checked, sorted by name.
pub fn all(root: &Path) -> Result<Vec<Core>> {
    load_all(&root.join("cores"), Core::load)
}

/// What is built from a recipe: its directory's name, its recipe and its patches.
pub struct Component {
    pub name: String,
    pub recipe: Recipe,
    /// The files of `patches/`, in the order they are applied to the source.
    pub patches: Vec<PathBuf>,
    /// The files of `licenses/`: licence texts that the source leaves out.
    licenses: Vec<PathBuf>,
    /// Text of `recipe.toml`.
    recipe_text: String,
}

/// A core: what it is built from, its engine manifest and its list of multitap games.
pub struct Core {
    pub component: Component,
    /// Path and text of `engine.toml`.
    engine: (PathBuf, String),
    /// `multitaps.toml`, for the game host's `--multitaps`.
    multitaps: Option<PathBuf>,
}

impl Component {
    fn load(dir: &Path, name: &str) -> Result<Self> {
        let directory = dir.join(name);
        let recipe_path = directory.join("recipe.toml");
        let recipe_text = fs::read_to_string(&recipe_path)
            .with_context(|| format!("failed to read {}", recipe_path.display()))?;
        let recipe =
            Recipe::parse(&recipe_text).with_context(|| recipe_path.display().to_string())?;
        Ok(Self {
            name: name.to_owned(),
            recipe,
            patches: patches(&directory.join("patches"))?,
            licenses: files(&directory.join("licenses"))?,
            recipe_text,
        })
    }

    /// Names the files whose licence could not be checked, as annotations on GitHub.
    fn warn_of_unverified(&self, dir: &str) {
        let annotate = std::env::var_os("GITHUB_ACTIONS").is_some_and(|value| value == "true");
        let name = &self.name;
        for file in &self.recipe.unverified {
            let message = format!(
                "{name}: {} is compiled in and its licence is unverified",
                file.display()
            );
            if annotate {
                println!("::warning file={dir}/{name}/recipe.toml::{message}");
            } else {
                println!("warning: {message}");
            }
        }
    }
}

impl Core {
    fn load(dir: &Path, name: &str) -> Result<Self> {
        let component = Component::load(dir, name)?;
        ensure!(!component.recipe.systems.is_empty(), "no system listed");
        ensure!(
            component.recipe.links.is_empty(),
            "a core links only against what ADR 0022 allows"
        );
        let directory = dir.join(name);
        let engine_path = directory.join("engine.toml");
        let engine = fs::read_to_string(&engine_path)
            .with_context(|| format!("failed to read {}", engine_path.display()))?;
        let multitaps = Some(directory.join("multitaps.toml")).filter(|path| path.exists());
        check_engine(name, &component.recipe, &engine, multitaps.is_some())
            .with_context(|| engine_path.display().to_string())?;
        Ok(Self {
            component,
            engine: (engine_path, engine),
            multitaps,
        })
    }
}

/// Loads each directory of `dir` with `load`, sorted by name.
fn load_all<T>(dir: &Path, load: impl Fn(&Path, &str) -> Result<T>) -> Result<Vec<T>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("failed to read {}", dir.display()))? {
        let entry = entry.with_context(|| format!("failed to read {}", dir.display()))?;
        if entry.path().is_dir() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    ensure!(!names.is_empty(), "nothing in {}", dir.display());
    names
        .into_iter()
        .map(|name| load(dir, &name).with_context(|| name.clone()))
        .collect()
}

/// The files of `dir`, sorted by name; none when it does not exist.
fn files(dir: &Path) -> Result<Vec<PathBuf>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut files = fs::read_dir(dir)
        .and_then(|entries| {
            entries
                .map(|entry| Ok(entry?.path()))
                .collect::<Result<Vec<_>, _>>()
        })
        .with_context(|| format!("failed to read {}", dir.display()))?;
    files.sort();
    Ok(files)
}

/// The patches of `dir`, sorted by name; none when it does not exist.
pub fn patches(dir: &Path) -> Result<Vec<PathBuf>> {
    let patches = files(dir)?;
    for path in &patches {
        ensure!(
            path.extension()
                .is_some_and(|extension| extension == "patch"),
            "{} is not a .patch file",
            path.display()
        );
    }
    Ok(patches)
}

/// Checks that the engine manifest of core `name` parses as the shell reads
/// it, runs the recipe's systems, places the buttons of each, loads the core the
/// recipe builds, and names the core's data and its list of multitap games if it
/// has them.
fn check_engine(name: &str, recipe: &Recipe, manifest: &str, multitaps: bool) -> Result<()> {
    let engine = Engine::parse(name, manifest)?;
    let mut expected: Vec<SystemId> = recipe.systems.clone();
    let mut actual: Vec<SystemId> = engine.systems().to_vec();
    expected.sort_by_key(|system| system.as_str());
    actual.sort_by_key(|system| system.as_str());
    ensure!(
        expected == actual,
        "the manifest runs systems {actual:?}, the recipe {expected:?}"
    );
    for &system in engine.systems() {
        ensure!(
            engine.buttons(system).is_some(),
            "no `[buttons.{system}]` places the buttons of the system"
        );
    }
    let library = format!("{LIBRARY_DIR}/{name}_libretro.so");
    let cores = engine.flag_values("--core");
    if cores != [library.as_str()] {
        bail!("`--core` must be {library} once, not {cores:?}");
    }
    let expected = (!recipe.data.is_empty()).then(|| format!("{DATA_DIR}/{name}"));
    let actual = engine.flag_values("--system-dir");
    ensure!(
        actual == Vec::from_iter(expected.as_deref()),
        "`--system-dir` must be {expected:?}, not {actual:?}"
    );
    let expected = multitaps.then(|| format!("{MULTITAPS_DIR}/{name}.toml"));
    let actual = engine.flag_values("--multitaps");
    ensure!(
        actual == Vec::from_iter(expected.as_deref()),
        "`--multitaps` must be {expected:?}, not {actual:?}"
    );
    Ok(())
}

/// Where the image installs the cores.
const LIBRARY_DIR: &str = "/usr/lib/libretro";
/// Where the image installs their data, in a directory each.
const DATA_DIR: &str = "/usr/share/hearth/cores";
/// Where the image installs their lists of multitap games.
const MULTITAPS_DIR: &str = "/usr/share/hearth/multitaps";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_patches_of_a_core_are_sorted_by_name() -> Result<()> {
        let directory = tempfile::tempdir()?;
        assert!(patches(&directory.path().join("patches"))?.is_empty());

        let path = |name: &str| directory.path().join(name);
        for name in ["0002-b.patch", "0001-c.patch", "0010-a.patch"] {
            fs::write(path(name), "")?;
        }
        assert_eq!(
            patches(directory.path())?,
            ["0001-c.patch", "0002-b.patch", "0010-a.patch"].map(path)
        );

        fs::write(path("0003.diff"), "")?;
        assert!(patches(directory.path()).is_err());
        Ok(())
    }
}
