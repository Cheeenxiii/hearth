//! The files of games, as a player has them: which files of a folder, a drive or an archive
//! are games, what goes with each, and what a `.hearth` package says.
//!
//! The library of the console imports what it finds with this crate, and the preparation
//! tool, on the player's computer, writes packages that it reads back with it, so that both
//! agree on every game. Decisions are recorded in `docs/adr/0018-game-library.md`, covers in
//! `docs/adr/0021-game-visuals.md`, games of several files in
//! `docs/adr/0031-games-of-several-files.md`, Windows games in
//! `docs/adr/0037-the-engine-for-windows-games.md`.
//!
//! The API is blocking.

pub mod catalog;
pub mod chd;
mod confinement;
pub mod cover;
mod cue;
mod disc;
pub mod discs;
mod encryption;
pub mod files;
pub mod format;
pub mod installers;
pub mod interrupt;
pub mod package;
mod pe;
pub mod scan;
pub mod title;
pub mod windows;

pub use chd::{DISC_READER, read_disc};
