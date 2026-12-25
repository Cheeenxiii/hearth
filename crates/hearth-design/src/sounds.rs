//! The vendored interface sounds, from Google's Material sound resources, each
//! at the level `docs/design/design-system.md` ("Sound") gives it.

/// A moment of the interface that has a sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sound {
    Move,
    Boundary,
    Accept,
    Back,
    Toggle,
    PanelOpen,
    PanelClose,
    Launch,
    Notice,
    Error,
}

impl Sound {
    /// In the order of the variants: a sound is at the place `self as usize`.
    pub const ALL: [Self; 10] = [
        Self::Move,
        Self::Boundary,
        Self::Accept,
        Self::Back,
        Self::Toggle,
        Self::PanelOpen,
        Self::PanelClose,
        Self::Launch,
        Self::Notice,
        Self::Error,
    ];

    /// Its WAV file: 16-bit PCM at 48 kHz, of one or two channels.
    pub fn wav(self) -> &'static [u8] {
        match self {
            Self::Move => {
                include_bytes!("../assets/material-sounds/navigation_forward-selection-minimal.wav")
            }
            Self::Boundary => include_bytes!("../assets/material-sounds/ui_tap-variant-01.wav"),
            Self::Accept => include_bytes!("../assets/material-sounds/notification_simple-01.wav"),
            Self::Back => include_bytes!("../assets/material-sounds/navigation-cancel.wav"),
            Self::Toggle => include_bytes!("../assets/material-sounds/state-change_confirm-up.wav"),
            Self::PanelOpen => include_bytes!("../assets/material-sounds/ui_unlock.wav"),
            Self::PanelClose => include_bytes!("../assets/material-sounds/ui_lock.wav"),
            Self::Launch => {
                include_bytes!("../assets/material-sounds/hero_simple-celebration-03.wav")
            }
            Self::Notice => include_bytes!("../assets/material-sounds/notification_simple-02.wav"),
            Self::Error => include_bytes!("../assets/material-sounds/alert_error-03.wav"),
        }
    }

    /// The level its loudest sample plays at, in decibels of full scale. It
    /// gives the sound the loudness of the design system, which the tests of
    /// `hearth-sounds` measure.
    pub fn peak_db(self) -> f32 {
        match self {
            Self::Move => -26.4,
            Self::Boundary => -24.4,
            Self::Accept => -25.7,
            Self::Back => -19.8,
            Self::Toggle => -25.4,
            Self::PanelOpen => -22.9,
            Self::PanelClose => -18.4,
            Self::Launch => -20.0,
            Self::Notice => -21.4,
            Self::Error => -19.3,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_at_its_place() {
        for (place, sound) in Sound::ALL.into_iter().enumerate() {
            assert_eq!(sound as usize, place, "{sound:?}");
        }
    }
}
