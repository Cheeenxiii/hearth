//! The preparation tool, on the player's computer: it makes one `.hearth` package of a game,
//! with its title and its cover, from the files the player has.
//!
//! It finds games and reads its packages back with `hearth-game-files`, the code of the
//! console, so that a package it writes is one that Hearth imports. The files of the player
//! are only read. Decisions are recorded in `docs/adr/0091-the-preparation-tool.md`.
//!
//! The API is blocking.

mod copy;
mod cover;
mod pack;
mod patch;
mod search;

pub use cover::CoverError;
pub use hearth_game::{GameId, SystemId};
pub use hearth_game_files::interrupt::Interrupt;
pub use hearth_game_files::scan::{Candidate, Refused};
pub use pack::{Order, PackError, Packed, Packer};
pub use patch::{Format, Patch, PatchError, Verified};
pub use search::{Found, reason, search};
