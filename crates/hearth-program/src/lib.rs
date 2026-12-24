//! What Hearth's engines for programs share, `hearth-pc` and `hearth-native`:
//! the layers a program runs over, how it is started, and its life in a game
//! unit (`protocols/engine-manifest.md`). A program draws its own windows,
//! plays its own sound and reads the controllers itself.

pub mod child;
mod compositor;
mod exit;
pub mod layers;
pub mod namespace;
mod session;

pub use compositor::Compositor;
pub use exit::{Exit, Failure, StatusContext, exit_code};
pub use session::Session;
