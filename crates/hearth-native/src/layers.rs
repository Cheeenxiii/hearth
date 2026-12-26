//! What a program sees of its files, as mounts in the engine's namespace.
//!
//! `/run/hearth/home` and `/run/hearth/program` are each a stack of the
//! directories of the same name in, from the top:
//!
//! | Layer | Holds |
//! |---|---|
//! | the player's directory | what the program writes |
//! | `setup/` | what the preparation wrote |
//! | `files/` | the player's files that have a place |
//! | `content/` | the downloads and the files of the recipe |
//!
//! The last three are in the directory of what was installed, with
//! `files/given/`, the player's other files, which the program finds in
//! `/run/hearth/files`. The directories themselves are hidden from it. During a
//! preparation `setup/` is the layer that is written, below no other.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, ensure};
use hearth_program::layers::{Mounts, Saves};
use hearth_recipe::{FILES, HOME, PROGRAM};

/// The layers the program writes.
pub const PLAYER_LAYERS: &[&str] = &["home", "program"];

/// What the preparation of the program wrote.
pub const SETUP: &str = "setup";

/// The player's files that have no place of their own.
const GIVEN: &str = "files/given";

/// Where the program sees its cache.
pub const CACHE: &str = "/run/hearth/cache";

/// What an installation left in its directory.
#[derive(Debug)]
pub struct Installed {
    /// The directories of `{home}` and of `{program}`, from the top.
    home: Vec<PathBuf>,
    program: Vec<PathBuf>,
    /// The directory of the player's files that have no place of their own, if
    /// there is one, and the extension of each, by its id.
    given_directory: Option<PathBuf>,
    given: BTreeMap<String, Option<String>>,
}

impl Installed {
    /// `over` names the layers over `content/`, from the top, that not every
    /// program has.
    pub fn open(directory: &Path, over: &[&str]) -> anyhow::Result<Installed> {
        let given = directory.join(GIVEN);
        let given_directory = is_there(&given)?.then_some(given);
        Ok(Installed {
            home: layers(directory, over, "home")?,
            program: layers(directory, over, "program")?,
            given: match &given_directory {
                Some(given) => given_files(given)
                    .with_context(|| format!("cannot read {}", given.display()))?,
                None => BTreeMap::new(),
            },
            given_directory,
        })
    }

    /// The player's files that have no place of their own: the extension of
    /// each, by its id.
    pub fn given(&self) -> &BTreeMap<String, Option<String>> {
        &self.given
    }

    /// Mounts the layers with those of `saves` above, and `cache`, the
    /// program's own part of the engine's.
    pub fn mount(&self, mounts: &mut Mounts, saves: &Saves, cache: &Path) -> anyhow::Result<()> {
        for (name, lower, target) in [
            ("home", &self.home, HOME),
            ("program", &self.program, PROGRAM),
        ] {
            let lower: Vec<_> = lower.iter().map(PathBuf::as_path).collect();
            mounts.overlay(&lower, &saves.layer(name), target_directory(target)?)?;
        }
        if let Some(given) = &self.given_directory {
            mounts.bind(given, target_directory(FILES)?)?;
        }
        fs::create_dir_all(cache).with_context(|| format!("cannot create {}", cache.display()))?;
        mounts.bind(cache, target_directory(CACHE)?)
    }
}

/// The directories `name` of the installed layers, from the top.
fn layers(installed: &Path, over: &[&str], name: &str) -> anyhow::Result<Vec<PathBuf>> {
    let mut layers = Vec::new();
    for layer in over {
        let directory = installed.join(layer).join(name);
        if is_there(&directory)? {
            layers.push(directory);
        }
    }
    let content = installed.join("content").join(name);
    ensure!(is_there(&content)?, "{} is missing", content.display());
    layers.push(content);
    Ok(layers)
}

fn is_there(directory: &Path) -> anyhow::Result<bool> {
    directory
        .try_exists()
        .with_context(|| format!("cannot read {}", directory.display()))
}

fn target_directory(path: &str) -> anyhow::Result<&Path> {
    fs::create_dir_all(path).with_context(|| format!("cannot create {path}"))?;
    Ok(Path::new(path))
}

fn given_files(directory: &Path) -> anyhow::Result<BTreeMap<String, Option<String>>> {
    fs::read_dir(directory)?
        .map(|entry| {
            let name = entry?.file_name();
            let name = name.to_str().context("a file of the player's has no id")?;
            // An id has no dot.
            Ok(match name.split_once('.') {
                Some((id, extension)) => (id.to_owned(), Some(extension.to_owned())),
                None => (name.to_owned(), None),
            })
        })
        .collect()
}
