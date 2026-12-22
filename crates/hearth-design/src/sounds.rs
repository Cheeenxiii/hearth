//! The vendored interface sounds of UI SFX, each at the level
//! `docs/design/design-system.md` ("Sound") gives it.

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
            Self::Move => include_bytes!("../assets/uisfx-zen/hover.wav"),
            Self::Boundary => include_bytes!("../assets/uisfx-zen/press.wav"),
            Self::Accept => include_bytes!("../assets/uisfx-zen/select.wav"),
            Self::Back => include_bytes!("../assets/uisfx-zen/back.wav"),
            Self::Toggle => include_bytes!("../assets/uisfx-zen/toggle-on.wav"),
            Self::PanelOpen => include_bytes!("../assets/uisfx-zen/open.wav"),
            Self::PanelClose => include_bytes!("../assets/uisfx-zen/close.wav"),
            Self::Launch => include_bytes!("../assets/uisfx-zen/start.wav"),
            Self::Notice => include_bytes!("../assets/uisfx-zen/notification.wav"),
            Self::Error => include_bytes!("../assets/uisfx-zen/error.wav"),
        }
    }

    /// The level its loudest sample plays at, in decibels of full scale. It
    /// gives the sound the loudness of the design system, which the shell's
    /// tests measure.
    pub fn peak_db(self) -> f32 {
        match self {
            Self::Move => -26.3,
            Self::Boundary => -24.7,
            Self::Accept => -24.8,
            Self::Back => -23.6,
            Self::Toggle => -24.5,
            Self::PanelOpen => -26.4,
            Self::PanelClose => -25.7,
            Self::Launch => -20.3,
            Self::Notice => -22.9,
            Self::Error => -23.2,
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
