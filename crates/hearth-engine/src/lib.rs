//! What Hearth's engines share (`protocols/engine-manifest.md`): the control
//! interface `org.hearth.Game1`, the settings it carries, and the duties of the
//! main process of a game unit.

pub mod control;
mod discs;
mod save_error;
mod settings;
pub mod unit;

pub use discs::DiscStatus;
pub use save_error::SaveError;
pub use settings::{
    ButtonLabels, ConfirmButton, ControllerHints, Picture, PictureSettings, Surround,
};
