//! Hearth's game library: the games on the console, their titles and covers, and import
//! from USB drives.
//!
//! A game is identified by its game id, the SHA-256 of its game file
//! (`protocols/engine-manifest.md`). Games come from a mounted drive as raw game files,
//! game files inside ZIP archives, or `.hearth` packages; titles come from a package, from
//! the catalog files of the image, or from the file name. Decisions are recorded in
//! `docs/adr/0018-game-library.md`, covers in `docs/adr/0021-game-visuals.md`.
//!
//! The API is blocking: the shell calls it from worker threads.

mod catalog;
mod cover;
mod encryption;
mod format;
mod import;
mod interrupt;
mod library;
mod package;
mod scan;
mod title;

pub use format::{PACKAGE_EXTENSION, extensions};
pub use import::{ImportEnd, ImportEvent, ImportReport, STORAGE_RESERVE};
pub use interrupt::{Interrupt, Interruption};
pub use library::{Error, Game, Library, Result};
pub use scan::{Candidate, DriveContents, FileName, NotImported, Reason};
