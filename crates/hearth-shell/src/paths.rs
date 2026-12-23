//! Where the shell finds engines, the player's data and the catalog, and
//! keeps settings.

use std::path::{Path, PathBuf};

/// Catalog files installed by the image (ADR 0018).
pub const CATALOG_DIR: &str = "/usr/share/hearth/catalog";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// The player's data, which `hearth-library` lays out, and which game
    /// units see only their own part of.
    pub data: PathBuf,
    /// Engine manifests (`protocols/engine-manifest.md`).
    pub engines: PathBuf,
    /// Catalog files that name games by their hash.
    pub catalog: PathBuf,
    /// The program that reads discs for the library.
    pub disc_reader: PathBuf,
    /// The console-wide settings the player changed.
    pub settings: PathBuf,
    /// The update of the system applied last.
    pub update: PathBuf,
    /// The record of the first boot.
    pub first_boot: PathBuf,
}

impl Paths {
    /// Paths of an installed system: engines, catalog and reader of discs from the
    /// image, player data under `data`, normally `/var/lib/hearth`.
    pub fn new(engines: PathBuf, catalog: PathBuf, disc_reader: PathBuf, data: &Path) -> Self {
        Self {
            data: data.to_owned(),
            engines,
            catalog,
            disc_reader,
            settings: data.join("settings.toml"),
            update: data.join("update.toml"),
            first_boot: data.join("first-boot.toml"),
        }
    }
}
