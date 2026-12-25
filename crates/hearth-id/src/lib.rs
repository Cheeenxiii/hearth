//! What identifies a game and a profile on every device of a home, and what a file of
//! either may be called.
//!
//! These are apart from `hearth-games`, which starts games, for the programs that only
//! store or pass on what a console made.

mod game;
mod names;
mod profile;

pub use game::{GameId, InvalidGameId};
pub use names::{TITLE_LIMIT, is_bidi_format, is_storable};
pub use profile::{InvalidProfileId, ProfileId};
