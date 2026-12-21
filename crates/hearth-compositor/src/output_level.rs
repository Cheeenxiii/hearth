//! The level of an output's picture (ADR 0017): from 1 (normal) to 0
//! (black), reached by a linear fade of the length the shell asks for. At 0
//! the output is turned off once the fade has ended and a black frame is on
//! screen, unless that failed since the last request; any level above 0
//! turns it on first.

use std::time::{Duration, Instant};

/// Length of the fade that returns every output to level 1 when the shell
/// object is destroyed: as long as a foreground transition, so a restarting
/// shell finds the console lit again without a jump to full brightness.
pub const RESTORE_FADE: Duration = Duration::from_millis(250);

/// The level of one output and whether it is on.
#[derive(Debug, Clone, Copy)]
pub struct OutputLevel {
    from: f32,
    target: f32,
    started: Instant,
    duration: Duration,
    on: bool,
    /// Whether the fade has ended, as the one timer that ends fades reports.
    ended: bool,
    /// Whether turning the output off failed since the last request.
    off_failed: bool,
}

impl OutputLevel {
    /// An output at level 1, on.
    pub fn new(now: Instant) -> OutputLevel {
        OutputLevel {
            from: 1.0,
            target: 1.0,
            started: now,
            duration: Duration::ZERO,
            on: true,
            ended: true,
            off_failed: false,
        }
    }

    /// An output at level 0, already off.
    pub fn dark(now: Instant) -> OutputLevel {
        OutputLevel {
            from: 0.0,
            target: 0.0,
            on: false,
            ..OutputLevel::new(now)
        }
    }

    /// The level shown at `now`.
    pub fn value(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.started);
        let progress = if elapsed >= self.duration {
            1.0
        } else {
            elapsed.as_secs_f32() / self.duration.as_secs_f32()
        };
        self.from + (self.target - self.from) * progress
    }

    /// The level the running fade ends at, or the level reached.
    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Whether the level still moves at `now`.
    pub fn is_fading(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) < self.duration
    }

    /// Whether the output is at 1 for good.
    pub fn is_normal(&self, now: Instant) -> bool {
        self.target == 1.0 && !self.is_fading(now)
    }

    /// Starts a fade from the current level to `target`, clamped to 0..1,
    /// lasting `duration`.
    pub fn fade_to(&mut self, target: f32, duration: Duration, now: Instant) {
        self.from = self.value(now);
        self.target = target.clamp(0.0, 1.0);
        self.started = now;
        self.duration = duration;
        self.ended = false;
        self.off_failed = false;
    }

    /// Records that the running fade has ended.
    pub fn end_fade(&mut self) {
        self.ended = true;
    }

    /// Records that the output could not be turned off: it stays on, black,
    /// and is not tried again until the next fade.
    pub fn turn_off_failed(&mut self) {
        self.off_failed = true;
    }

    /// Whether the output is off while a fade to `target` asks for a
    /// picture, so it must be turned on before the fade starts.
    pub fn needs_power_on(&self, target: f32) -> bool {
        !self.on && target.clamp(0.0, 1.0) > 0.0
    }

    /// Whether the output is on, its fade to 0 has ended, and it is to be
    /// turned off once a black frame is on screen.
    pub fn awaits_off(&self) -> bool {
        self.on && self.target == 0.0 && self.ended && !self.off_failed
    }

    pub fn set_on(&mut self, on: bool) {
        self.on = on;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn a_fade_is_linear_and_settles_at_its_target() {
        let start = Instant::now();
        let mut level = OutputLevel::new(start);
        assert!(level.is_normal(start));
        level.fade_to(0.3, SECOND, start);
        assert!(level.is_fading(start + SECOND / 2));
        assert!((level.value(start + SECOND / 2) - 0.65).abs() < 1e-6);
        assert!(!level.is_fading(start + SECOND));
        assert_eq!(level.value(start + SECOND), 0.3);
        assert_eq!(level.value(start + 2 * SECOND), 0.3);
        assert!(!level.is_normal(start + SECOND));
    }

    #[test]
    fn a_new_request_starts_from_the_current_level() {
        let start = Instant::now();
        let mut level = OutputLevel::new(start);
        level.fade_to(0.0, SECOND, start);
        let midway = start + SECOND / 2;
        level.fade_to(1.0, SECOND, midway);
        assert!((level.value(midway) - 0.5).abs() < 1e-6);
        assert_eq!(level.value(midway + SECOND), 1.0);
    }

    #[test]
    fn a_fade_without_duration_ends_at_once() {
        let start = Instant::now();
        let mut level = OutputLevel::new(start);
        level.fade_to(0.5, Duration::ZERO, start);
        assert!(!level.is_fading(start));
        assert_eq!(level.value(start), 0.5);
    }

    #[test]
    fn levels_are_clamped() {
        let start = Instant::now();
        let mut level = OutputLevel::new(start);
        level.fade_to(-2.0, Duration::ZERO, start);
        assert_eq!(level.value(start), 0.0);
        level.fade_to(7.0, Duration::ZERO, start);
        assert_eq!(level.value(start), 1.0);
    }

    #[test]
    fn the_output_turns_off_after_a_fade_to_zero_and_on_for_any_other_level() {
        let start = Instant::now();
        let mut level = OutputLevel::new(start);
        level.fade_to(0.0, SECOND, start);
        assert!(!level.awaits_off());
        level.end_fade();
        assert!(level.awaits_off());
        level.set_on(false);
        assert!(!level.awaits_off());
        assert!(!level.needs_power_on(0.0));
        assert!(!level.needs_power_on(-1.0));
        assert!(level.needs_power_on(0.2));
        level.fade_to(0.2, SECOND, start + SECOND);
        assert_eq!(level.value(start + SECOND), 0.0);
    }

    #[test]
    fn a_dark_output_is_off_until_a_level_asks_for_a_picture() {
        let start = Instant::now();
        let level = OutputLevel::dark(start);
        assert_eq!(level.value(start), 0.0);
        assert!(!level.is_on());
        assert!(!level.is_normal(start));
        assert!(!level.awaits_off());
        assert!(level.needs_power_on(1.0));
    }

    #[test]
    fn only_the_timer_ends_a_fade_for_the_turn_off() {
        let start = Instant::now();
        let mut level = OutputLevel::new(start);
        level.fade_to(0.0, SECOND, start);
        assert!(!level.is_fading(start + SECOND));
        assert!(!level.awaits_off());
    }

    #[test]
    fn a_failed_turn_off_is_not_tried_again_until_the_next_request() {
        let start = Instant::now();
        let mut level = OutputLevel::new(start);
        level.fade_to(0.0, Duration::ZERO, start);
        level.end_fade();
        assert!(level.awaits_off());
        level.turn_off_failed();
        assert!(!level.awaits_off());
        level.fade_to(0.0, Duration::ZERO, start);
        level.end_fade();
        assert!(level.awaits_off());
    }
}
