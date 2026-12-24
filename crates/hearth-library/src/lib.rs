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
//! profiles in `docs/adr/0029-player-profiles.md`, transfers in
//! `docs/adr/0051-one-place-to-add-games-and-apps.md`.
//!
//! The API is blocking: the shell calls it from worker threads.

mod catalog;
mod chd;
mod cover;
mod cue;
mod database;
mod disc;
mod discs;
mod encryption;
mod files;
mod format;
mod import;
mod installers;
mod interrupt;
mod kept;
mod library;
mod package;
mod pe;
mod profiles;
mod recipe;
mod saves;
mod scan;
mod title;
mod transfers;
mod windows;

pub use chd::{DISC_READER, read_disc};
pub use format::{PACKAGE_EXTENSION, extensions};
pub use import::{ImportEnd, ImportEvent, ImportReport, STORAGE_RESERVE};
pub use installers::{InstallerFailed, InstallerRun, InstallerRunner};
pub use interrupt::{Interrupt, Interruption};
pub use library::{Error, Game, Library, Play, Result};
pub use profiles::{MAX_PROFILE_NAME, MAX_PROFILES, Profile, ProfileName};
pub use recipe::{RECIPE_EXTENSION, RecipeFileError, read_recipe};
pub use saves::Save;
pub use scan::{Candidate, DriveContents, FileName, NotImported, Reason};
pub use transfers::{
    Carrier, Hold, Need, Transfer, TransferFailure, TransferId, TransferProgress, TransferRequest,
};
