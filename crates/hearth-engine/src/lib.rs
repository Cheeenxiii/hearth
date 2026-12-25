//! What Hearth's engines share (`protocols/engine-manifest.md`): the control
//! interface `org.hearth.Game1`, the settings it carries, the duties of the
//! main process of a game unit, their side of `hearth_game_v1`, and the size at which a game is drawn.

mod achievements;
pub mod cache;
pub mod control;
mod discs;
pub mod game_protocol;
pub mod levels;
mod save_error;
mod settings;
pub mod unit;

pub use achievements::AchievementProgress;
pub use discs::DiscStatus;
pub use save_error::SaveError;
pub use settings::{Picture, PictureSettings, Surround};
