//! The layers a game runs over, as overlays in the engine's mount namespace:
//!
//! | Mounted at | Below | Above |
//! |---|---|---|
//! | [`MOUNT_POINT`] | the environment Proton prepared | the cache |
//! | its prefix, `pfx` | the environment's | the player's directory |
//! | the prefix's `C:\windows` and `C:\vrclient` | the environment's | the cache |
//! | the directory of the game's files | itself | the player's directory |
//!
//! A game that was installed has no directory of its own files: what its
//! installer wrote is a layer between the environment Proton prepared and the
//! player's directory. An installer runs over the environment too, with that
//! layer above.
//!
//! What goes to the cache is deleted when the game ends. The layers themselves
//! are hidden from the game.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use hearth_program::layers::{Layer, Mounts, Saves, Scratch};

use crate::environment::Environment;
use crate::proton::prefix;

/// Where every game sees its environment. It never changes: programs write
/// paths in their registry.
const MOUNT_POINT: &str = "/tmp/hearth-pc";

/// Directories of the environment's `C:` that belong to the system. Proton
/// copies its libraries there at every start.
const SYSTEM_DIRECTORIES: [&str; 2] = ["windows", "vrclient"];

/// The files of a game.
#[derive(Clone, Copy, Debug)]
pub enum Content<'a> {
    /// The directory the player brought.
    Files(&'a Path),
    /// The layer its installer wrote.
    Setup(&'a Path),
}

impl Content<'_> {
    fn directory(&self) -> &Path {
        match self {
            Content::Files(directory) | Content::Setup(directory) => directory,
        }
    }

    /// Where the running game sees its file `path`.
    pub fn seen(&self, path: &Path) -> PathBuf {
        match self {
            Content::Files(_) => path.to_owned(),
            Content::Setup(setup) => path.strip_prefix(setup).map_or_else(
                |_| path.to_owned(),
                |below| prefix(Path::new(MOUNT_POINT)).join(below),
            ),
        }
    }
}

/// The player's layers.
pub const PLAYER_LAYERS: &[&str] = &["environment", "game"];

/// The layer an installer writes, in the directory it is given.
const SETUP: &str = "setup";

/// The mounted layers of a running game.
#[derive(Debug)]
pub struct Layers(Mounts);

impl Layers {
    /// Mounts the layers, then hides the directories they are made of.
    pub fn mount(
        environment: &Environment,
        content: Content<'_>,
        saves: &Saves,
        scratch: &Scratch,
        cache: &Path,
    ) -> anyhow::Result<Layers> {
        let mut layers = Layers::with_data(environment, scratch)?;
        let system = prefix(environment.path());
        let mut lower = vec![system.as_path()];
        if let Content::Setup(setup) = content {
            lower.insert(0, setup);
        }
        let prefix = prefix(layers.data());
        layers
            .0
            .overlay(&lower, &saves.layer("environment"), &prefix)?;
        for name in SYSTEM_DIRECTORIES {
            let below = Path::new("drive_c").join(name);
            let target = prefix.join(&below);
            let lower: Vec<_> = lower
                .iter()
                .map(|layer| layer.join(&below))
                .filter(|directory| directory.is_dir())
                .collect();
            let lower: Vec<_> = lower.iter().map(PathBuf::as_path).collect();
            layers.0.overlay(&lower, &scratch.layer(name), &target)?;
        }
        let directory = content.directory();
        match content {
            Content::Files(files) => {
                layers.0.overlay(&[files], &saves.layer("game"), files)?;
            }
            Content::Setup(_) => layers.0.hide(directory)?,
        }
        layers.0.hide(saves.path())?;
        layers.0.hide(cache)?;
        Ok(layers)
    }

    /// Mounts the environment, what the installers of `game` wrote if there is
    /// one, and `setup` in the directory `staging` above, for an installer to
    /// write to, then hides the directories.
    pub fn mount_setup(
        environment: &Environment,
        game: Option<&Path>,
        staging: &Path,
        scratch: &Scratch,
        cache: &Path,
    ) -> anyhow::Result<Layers> {
        let mut layers = Layers::with_data(environment, scratch)?;
        let target = prefix(layers.data());
        let setup = Layer::in_directory(staging, SETUP);
        let system = prefix(environment.path());
        let lower: Vec<_> = game.into_iter().chain([system.as_path()]).collect();
        layers.0.overlay(&lower, &setup, &target)?;
        if let Some(game) = game {
            layers.0.hide(game)?;
        }
        layers.0.hide(staging)?;
        layers.0.hide(cache)?;
        Ok(layers)
    }

    /// The directory Proton takes as its data, over which the others are.
    fn with_data(environment: &Environment, scratch: &Scratch) -> anyhow::Result<Layers> {
        let data = Path::new(MOUNT_POINT);
        fs::create_dir_all(data).with_context(|| format!("cannot create {}", data.display()))?;
        let mut mounts = Mounts::default();
        mounts.overlay(&[environment.path()], &scratch.layer("data"), data)?;
        Ok(Layers(mounts))
    }

    /// The environment, as Proton takes it.
    pub fn data(&self) -> &Path {
        Path::new(MOUNT_POINT)
    }

    /// Takes the layers apart.
    pub fn unmount(mut self) -> anyhow::Result<()> {
        self.0.unmount()
    }
}

/// Deletes the work directory of the layer an installer wrote in `staging`,
/// and returns that layer.
pub fn finish_setup(staging: &Path) -> anyhow::Result<PathBuf> {
    let setup = Layer::in_directory(staging, SETUP);
    setup.remove_work()?;
    Ok(setup.path().to_owned())
}
