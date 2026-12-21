//! The console-wide settings: those the shell applies to games, and those
//! of its own interface.

use hearth_games::PictureSettings;

/// Settings every game starts with, and the interface's.
///
/// The defaults are the ones `docs/design/content.md` and
/// `docs/design/design-system.md` specify for a new console.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Settings {
    pub picture: PictureSettings,
    /// Whether games may make controllers vibrate.
    pub vibration: bool,
    /// The "Interface size" setting.
    pub ui_scale: UiScale,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            picture: PictureSettings::default(),
            vibration: true,
            ui_scale: UiScale::Standard,
        }
    }
}

/// The steps of "Interface size", each a factor on every size of the
/// interface (`docs/design/design-system.md`, "Sizes").
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UiScale {
    Standard,
    Large,
    Larger,
}

impl UiScale {
    pub fn factor(self) -> f64 {
        match self {
            Self::Standard => 1.0,
            Self::Large => 1.15,
            Self::Larger => 1.3,
        }
    }
}
