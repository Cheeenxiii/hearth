//! How many emulated frames each displayed frame shows.
//!
//! When the display refreshes within [`LOCK_TOLERANCE`] of the game's frame
//! rate, every refresh shows exactly one new frame, as on the original
//! hardware: motion is perfectly even, and the game runs at the display's
//! rate, with audio resampled to match. Otherwise frames are emitted at the
//! game's own rate on the wall clock, which repeats or skips a frame now and
//! then, the best a fixed refresh rate allows.

use std::time::Instant;

/// Largest relative difference between refresh and frame rate at which
/// the game follows the display.
pub const LOCK_TOLERANCE: f64 = 0.01;
/// Frames the wall clock may owe before the debt is forgiven: after a
/// stall, the game resumes instead of racing to catch up.
const MAX_CATCH_UP: u64 = 3;
/// Weight of each new interval in the refresh estimate.
const SMOOTHING: f64 = 0.05;
/// Intervals in a row that disagree with the estimate before it is
/// started over: the output's rate changed.
const REJECTS_BEFORE_RESEED: u32 = 30;

#[derive(Debug)]
pub struct Pacing {
    fps: f64,
    /// Estimated display refresh interval, in seconds.
    refresh: Option<f64>,
    /// Intervals in a row outside the estimate's plausible range.
    rejected: u32,
    last_callback: Option<Instant>,
    /// Wall-clock origin and frames emitted since, when not locked.
    origin: Option<(Instant, u64)>,
}

impl Pacing {
    pub fn new(fps: f64) -> Pacing {
        Pacing {
            fps,
            refresh: None,
            rejected: 0,
            last_callback: None,
            origin: None,
        }
    }

    pub fn set_fps(&mut self, fps: f64) {
        self.fps = fps;
        self.origin = None;
    }

    /// Forgets timing across a pause.
    pub fn restart(&mut self) {
        self.last_callback = None;
        self.origin = None;
    }

    /// The display's rate over the game's while they are locked together.
    pub fn speed(&self) -> f64 {
        match self.locked_refresh() {
            Some(interval) => 1.0 / (interval * self.fps),
            None => 1.0,
        }
    }

    /// Frames to emulate for the display frame starting at `now`.
    pub fn frames_due(&mut self, now: Instant) -> u64 {
        if let Some(last) = self.last_callback.replace(now) {
            self.observe(now.duration_since(last).as_secs_f64());
        }
        if self.locked_refresh().is_some() {
            self.origin = None;
            return 1;
        }
        if !(self.fps.is_finite() && self.fps > 0.0) {
            return 1;
        }
        let (origin, emitted) = *self.origin.get_or_insert((now, 0));
        let target = (now.duration_since(origin).as_secs_f64() * self.fps) as u64 + 1;
        let due = target.saturating_sub(emitted);
        if due > MAX_CATCH_UP {
            self.origin = Some((now, 1));
            return 1;
        }
        self.origin = Some((origin, emitted + due));
        due
    }

    /// Updates the refresh estimate with one interval between callbacks.
    fn observe(&mut self, interval: f64) {
        if interval <= 0.0 {
            return;
        }
        // A gap of several refreshes (the compositor withheld callbacks)
        // says nothing about the rate; many in a row mean it changed.
        let plausible = self
            .refresh
            .is_none_or(|r| (r * 0.5..r * 1.5).contains(&interval));
        if plausible {
            self.rejected = 0;
            self.refresh = Some(
                self.refresh
                    .map_or(interval, |r| r + (interval - r) * SMOOTHING),
            );
        } else {
            self.rejected += 1;
            if self.rejected >= REJECTS_BEFORE_RESEED {
                self.rejected = 0;
                self.refresh = Some(interval);
            }
        }
    }

    fn locked_refresh(&self) -> Option<f64> {
        let refresh = self.refresh?;
        let ratio = refresh * self.fps;
        ((ratio - 1.0).abs() <= LOCK_TOLERANCE).then_some(refresh)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn refreshes(frames: u32, hz: f64) -> Duration {
        Duration::from_secs_f64(f64::from(frames) / hz)
    }

    fn simulate(fps: f64, hz: f64, refreshes_count: u32) -> (Vec<u64>, Pacing) {
        let start = Instant::now();
        let mut pacing = Pacing::new(fps);
        let due = (0..refreshes_count)
            .map(|i| pacing.frames_due(start + refreshes(i, hz)))
            .collect();
        (due, pacing)
    }

    #[test]
    fn a_game_boy_advance_on_a_60_hz_display_shows_one_frame_per_refresh() {
        let (due, pacing) = simulate(59.7275, 60.0, 600);
        assert!(due.iter().skip(30).all(|&d| d == 1), "{due:?}");
        assert!((pacing.speed() - 60.0 / 59.7275).abs() < 1e-3);
    }

    #[test]
    fn a_60_fps_game_on_a_90_hz_display_keeps_its_own_rate() {
        let (due, pacing) = simulate(60.0, 90.0, 900);
        let emitted: u64 = due.iter().sum();
        assert!((599..=601).contains(&emitted), "{emitted}");
        assert!(due.iter().all(|&d| d <= 1));
        assert_eq!(pacing.speed(), 1.0);
    }

    #[test]
    fn a_50_fps_game_on_a_60_hz_display_skips_no_frame() {
        let (due, _) = simulate(50.0, 60.0, 600);
        assert!((499..=501).contains(&due.iter().sum::<u64>()));
    }

    #[test]
    fn a_change_of_refresh_rate_is_followed() {
        let start = Instant::now();
        let mut pacing = Pacing::new(60.0);
        for i in 0..60 {
            pacing.frames_due(start + refreshes(i, 120.0));
        }
        let later = start + refreshes(60, 120.0);
        for i in 0..120 {
            pacing.frames_due(later + refreshes(i, 60.0));
        }
        assert!(
            (pacing.speed() - 1.0).abs() < 1e-3,
            "not locked to 60 Hz: {}",
            pacing.speed()
        );
    }

    #[test]
    fn a_stall_is_not_caught_up() {
        let start = Instant::now();
        let mut pacing = Pacing::new(50.0);
        let hz = 75.0;
        for i in 0..10 {
            pacing.frames_due(start + refreshes(i, hz));
        }
        assert_eq!(pacing.frames_due(start + Duration::from_secs(2)), 1);
    }
}
