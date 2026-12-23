//! The volume and the brightness, which the console's keys and the quick access
//! level rows change (`docs/design/feedback.md`, "Volume and brightness").
//!
//! The sound server keeps the volume and the kernel the brightness: the
//! shell shows what they report, and asks for a step from there.

/// The level indicator stays this long after the last change.
pub const INDICATOR_MS: u64 = 1500;

/// What one press changes, in percent.
const STEP: u8 = 5;
/// The panel is never turned off by its brightness.
const BRIGHTNESS_MINIMUM: u8 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Volume,
    Brightness,
}

/// A key of the console that changes a level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelKey {
    Step { level: Level, up: bool },
    Mute,
}

/// The level indicator while it shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Indicator {
    pub level: Level,
    pub until_ms: u64,
}

/// The volume of the output in use, in percent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Volume {
    pub percent: u8,
    /// Silent, whatever `percent` is, which it keeps.
    pub muted: bool,
}

impl Volume {
    /// The volume a step up or down asks for; none at the limit. A step up
    /// unmutes, a step down does not.
    pub(super) fn step(self, up: bool) -> Option<Self> {
        let next = step(self.percent, up, 0);
        match (up, next) {
            (true, None) if self.muted => Some(Self {
                muted: false,
                ..self
            }),
            (_, next) => next.map(|percent| Self {
                percent,
                muted: self.muted && !up,
            }),
        }
    }

    /// Muted or heard again, at the level it keeps.
    pub(super) fn toggle_mute(self) -> Self {
        Self {
            muted: !self.muted,
            ..self
        }
    }
}

/// The brightness a step up or down asks for; none at the limit.
pub(super) fn step_brightness(percent: u8, up: bool) -> Option<u8> {
    step(percent, up, BRIGHTNESS_MINIMUM)
}

/// The multiple of [`STEP`] above or below `percent`, from `minimum` to 100.
fn step(percent: u8, up: bool, minimum: u8) -> Option<u8> {
    if up {
        (percent < 100).then(|| (percent / STEP + 1) * STEP)
    } else {
        (percent > minimum).then(|| ((percent - 1) / STEP * STEP).max(minimum))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_land_on_multiples_of_five_and_stop_at_the_limits() {
        assert_eq!(step(50, true, 0), Some(55));
        assert_eq!(step(50, false, 0), Some(45));
        assert_eq!(step(52, true, 0), Some(55));
        assert_eq!(step(52, false, 0), Some(50));
        assert_eq!(step(98, true, 0), Some(100));
        assert_eq!(step(100, true, 0), None);
        assert_eq!(step(3, false, 0), Some(0));
        assert_eq!(step(0, false, 0), None);
        assert_eq!(step_brightness(7, false), Some(5));
        assert_eq!(step_brightness(5, false), None);
        assert_eq!(step_brightness(1, false), None);
    }

    #[test]
    fn a_step_up_unmutes_and_a_step_down_does_not() {
        let muted = |percent| Volume {
            percent,
            muted: true,
        };
        let heard = |percent| Volume {
            percent,
            muted: false,
        };
        assert_eq!(muted(40).step(true), Some(heard(45)));
        assert_eq!(muted(100).step(true), Some(heard(100)));
        assert_eq!(muted(40).step(false), Some(muted(35)));
        assert_eq!(muted(0).step(false), None);
        assert_eq!(heard(100).step(true), None);
    }
}
