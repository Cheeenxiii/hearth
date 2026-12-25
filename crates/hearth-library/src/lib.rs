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

mod additions;
mod caches;
mod catalog;
mod chd;
mod cover;
mod cue;
mod database;
mod disc;
mod discs;
mod encryption;
mod fetch;
mod files;
mod format;
mod hearth_apps;
mod import;
mod installers;
mod interrupt;
mod kept;
mod library;
mod limits;
mod matching;
mod overlay;
mod package;
mod pe;
mod places;
mod preparation;
mod profiles;
mod programs;
mod recipe;
mod saves;
mod scan;
mod title;
mod transfers;
mod tree;
mod unpack;
mod updates;
mod windows;

pub use additions::{Addition, Additions, PreviousVersion, Unchanged};
pub use chd::{DISC_READER, read_disc};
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
pub use programs::{
    FoundRecipe, FromGame, InstallProgress, InstallSizes, KnownProgram, NotInstalled, Parts,
    Prospect, find_parts,
};
pub use recipe::{RECIPE_EXTENSION, RecipeFileError, read_recipe};
pub use saves::{Save, Usage};
pub use scan::{Candidate, DriveContents, FileName, NotImported, Reason};
pub use transfers::{
    Carrier, Hold, Need, Transfer, TransferFailure, TransferId, TransferProgress, TransferRequest,
};
pub use unpack::{UnpackFailed, Unpacker};
pub use updates::arrange;
