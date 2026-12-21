//! The console-wide settings the shell applies to games.

use hearth_games::PictureSettings;

/// Settings every game starts with.
///
/// The defaults are the ones `docs/design/content.md` specifies for a new
/// console.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Settings {
    pub picture: PictureSettings,
    /// Whether games may make controllers vibrate.
    pub vibration: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            picture: PictureSettings::default(),
            vibration: true,
        }
    }
}
