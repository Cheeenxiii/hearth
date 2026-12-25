//! What the preparation tool does on the player's computer to make their files ready for
//! Hearth.

mod patch;

pub use patch::{Format, Patch, PatchError, Verified};
