//! Hearth's game library: the games on the console, their titles and covers, import from
//! USB drives, and the player profiles with their play history and saves.
//!
//! A game is identified by its game id, the SHA-256 of its data
//! (`protocols/engine-manifest.md`). Games come from a mounted drive as raw game files,
//! game files inside ZIP archives, or `.hearth` packages; titles come from a package, from
//! the catalog files of the image, or from the file name. Decisions are recorded in
//! `docs/adr/0018-game-library.md`, covers in `docs/adr/0021-game-visuals.md`,
//! games of several files in `docs/adr/0031-games-of-several-files.md`,
//! recipes in `docs/adr/0041-recipes.md`,
//! profiles in `docs/adr/0029-player-profiles.md`.
//!
//! The API is blocking: the shell calls it from worker threads.

mod database;
mod fetch;
mod hearth_apps;
mod import;
mod installers;
mod kept;
mod library;
mod limits;
mod places;
mod preparation;
mod profiles;
mod programs;
mod recipe;
mod saves;
mod scan;
mod tree;
mod unpack;

pub use hearth_game_files::{DISC_READER, read_disc};
use hearth_game_files::{
    catalog, chd, cover, discs, files, format, interrupt, package, title, windows,
};

pub use fetch::{FetchFailed, Fetcher};
pub use format::{PACKAGE_EXTENSION, extensions};
pub use hearth_apps::{HearthApps, ListError, LookError, Standing};
pub use import::{ImportEnd, ImportEvent, ImportReport, STORAGE_RESERVE};
pub use installers::{InstallerFailed, InstallerRun, InstallerRunner};
pub use interrupt::{Interrupt, Interruption};
pub use library::{Error, Game, GameFiles, Library, Play, Result};
pub use places::{GamesDrive, GamesDriveId, InvalidDriveId, Place};
pub use preparation::{PreparationFailed, Preparer};
pub use profiles::{MAX_PROFILE_NAME, MAX_PROFILES, Profile, ProfileName};
pub use programs::{FoundRecipe, InstallProgress, KnownProgram, NotInstalled, Parts, find_parts};
pub use recipe::{RECIPE_EXTENSION, RecipeFileError, read_recipe};
pub use saves::{Save, Usage};
pub use scan::{Candidate, DriveContents, FileName, NotImported, Reason};
pub use unpack::{UnpackFailed, Unpacker};
