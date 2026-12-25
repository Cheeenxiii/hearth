//! The screen of a console that has just been turned on.

use std::time::Duration;

use crate::libretro::Frame;

/// How long a screen may stay black for a console that shows one colour.
const LIMIT: Duration = Duration::from_secs(1);

/// Hides the plain colour, often white, that some consoles show from the
/// moment they are turned on until the game draws, so that the game does not
/// start with a flash.
pub struct PowerOn {
    /// The time left to the game; zero once it has drawn.
    left: Duration,
}

impl PowerOn {
    pub fn new() -> PowerOn {
        PowerOn { left: LIMIT }
    }

    /// Whether black takes the place of `frame`.
    pub fn hides(&mut self, frame: &Frame<'_>) -> bool {
        if !self.left.is_zero() && !frame.is_one_colour() {
            self.left = Duration::ZERO;
        }
        !self.left.is_zero()
    }

    /// Tells that a frame of the game passed, which lasts `period`, whether
    /// the core drew one or not.
    pub fn frame_passed(&mut self, period: Duration) {
        self.left = self.left.saturating_sub(period);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libretro::PixelFormat;

    const PERIOD: Duration = Duration::from_millis(20);

    fn hides(screen: &mut PowerOn, pixels: &[u8; 4]) -> bool {
        screen.hides(&Frame {
            pixels,
            width: 2,
            height: 1,
            pitch: 4,
            format: PixelFormat::Rgb565,
        })
    }

    #[test]
    fn one_colour_is_hidden_until_the_game_draws() {
        let mut screen = PowerOn::new();
        assert!(hides(&mut screen, &[0xff; 4]));
        assert!(!hides(&mut screen, &[0xff, 0xff, 0, 0]));
        assert!(!hides(&mut screen, &[0xff; 4]), "a flash of the game");
    }

    #[test]
    fn one_colour_is_hidden_for_a_second_at_most() {
        let mut screen = PowerOn::new();
        for _ in 0..49 {
            screen.frame_passed(PERIOD);
        }
        assert!(hides(&mut screen, &[0xff; 4]));
        screen.frame_passed(PERIOD);
        assert!(!hides(&mut screen, &[0xff; 4]));
    }
}
