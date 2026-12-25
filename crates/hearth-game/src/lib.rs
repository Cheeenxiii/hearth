//! What a game is to every part of Hearth: its id, the system it runs on, and the names it
//! may bring. It builds on every system that a program of Hearth runs on.

mod id;
mod installer;
mod names;
mod system;

pub use id::{GameId, InvalidGameId};
pub use installer::InstallerKind;
pub use names::{TITLE_LIMIT, is_bidi_format, is_storable};
pub use system::{SystemId, UnknownSystem};
