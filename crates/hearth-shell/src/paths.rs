//! Where the shell finds engines, the library and its catalog, and keeps
//! saves and settings.

use std::path::{Path, PathBuf};

use hearth_games::GameId;

/// Catalog files installed by the image (ADR 0018).
pub const CATALOG_DIR: &str = "/usr/share/hearth/catalog";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// The player's data, which game units see only their own part of.
    pub data: PathBuf,
    /// Engine manifests (`protocols/engine-manifest.md`).
    pub engines: PathBuf,
    /// The game library (`hearth-library`).
    pub library: PathBuf,
    /// Catalog files that name games by their hash.
    pub catalog: PathBuf,
    /// One directory of cartridge saves per game id.
    pub saves: PathBuf,
    /// The console-wide settings the player changed.
    pub settings: PathBuf,
    /// The update of the system applied last.
    pub update: PathBuf,
    /// The record of the first boot.
    pub first_boot: PathBuf,
}

impl Paths {
    /// Paths of an installed system: engines and catalog from the image,
    /// player data under `data`, normally `/var/lib/hearth`.
    pub fn new(engines: PathBuf, catalog: PathBuf, data: &Path) -> Self {
        Self {
            data: data.to_owned(),
            engines,
            library: data.join("library"),
            catalog,
            saves: data.join("saves"),
            settings: data.join("settings.toml"),
            update: data.join("update.toml"),
            first_boot: data.join("first-boot.toml"),
        }
    }

    pub fn save_dir(&self, game: &GameId) -> PathBuf {
        self.saves.join(game.to_string())
    }
}
