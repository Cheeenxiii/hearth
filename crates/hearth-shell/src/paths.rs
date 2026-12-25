//! Where the shell finds engines, the player's data, the catalog and the
//! pictures of profiles and of themes, and keeps settings.

use std::path::{Path, PathBuf};

/// Catalog files installed by the image (ADR 0018).
pub const CATALOG_DIR: &str = "/usr/share/hearth/catalog";
/// Pictures of profiles installed by the image (`hearth_design::avatars`).
pub const AVATARS_DIR: &str = "/usr/share/hearth/avatars";
/// Pictures of themes installed by the image (`hearth_design::themes`).
pub const THEMES_DIR: &str = "/usr/share/hearth/themes";

/// The files of the pictures that the view shows by their name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pictures {
    /// Those that profiles have.
    pub avatars: PathBuf,
    /// Those of the themes.
    pub themes: PathBuf,
}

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
    pub pictures: Pictures,
    /// The console-wide settings the player changed.
    pub settings: PathBuf,
    /// The update of the system applied last.
    pub update: PathBuf,
    /// The record of the first boot.
    pub first_boot: PathBuf,
}

impl Paths {
    /// Paths of an installed system: engines, catalog, reader of discs and
    /// pictures from the image, player data under `data`, normally
    /// `/var/lib/hearth`.
    pub fn new(
        engines: PathBuf,
        catalog: PathBuf,
        disc_reader: PathBuf,
        pictures: Pictures,
        data: &Path,
    ) -> Self {
        Self {
            data: data.to_owned(),
            engines,
            catalog,
            disc_reader,
            pictures,
            settings: data.join("settings.toml"),
            update: data.join("update.toml"),
            first_boot: data.join("first-boot.toml"),
        }
    }
}
