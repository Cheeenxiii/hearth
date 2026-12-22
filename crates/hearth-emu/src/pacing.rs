//! How many emulated frames each displayed frame shows.
//!
//! When a whole number of the display's refreshes lasts as long as one of the
//! game's frames, within [`LOCK_TOLERANCE`], every frame is shown for exactly
//! that many: motion is perfectly even, as on the original hardware, and the
//! game runs at the display's rate, with audio resampled to match. Otherwise
//! frames are emitted at the game's own rate on the wall clock, which holds
//! some a refresh longer than others, the best a fixed refresh rate allows.

use std::time::{Duration, Instant};

use crate::video;

/// Largest relative difference between the game's frame and a whole number of
/// refreshes at which the game follows the display.
pub const LOCK_TOLERANCE: f64 = 0.01;
/// Frames the wall clock may owe before the debt is forgiven: after a
/// stall, the game resumes instead of racing to catch up.
const MAX_CATCH_UP: u64 = 3;
/// Seconds of intervals that the refresh estimate averages. The instants of
/// callbacks are off by about as much at any rate, so the estimate is as
/// accurate at every rate when it spans a time, not a number of intervals.
const AVERAGED: f64 = 1.0;
/// Intervals in a row that disagree with the estimate before it is
/// started over: the output's rate changed.
const REJECTS_BEFORE_RESEED: u32 = 30;
/// Largest relative difference between two intervals in a row that are taken
/// for the display's refresh, to start an estimate from them.
const AGREEMENT: f64 = 0.25;

#[derive(Debug)]
pub struct Pacing {
    fps: f64,
    refresh: Option<Estimate>,
    /// Intervals in a row outside the estimate's plausible range.
    rejected: u32,
    /// The interval before the latest one.
    previous: Option<f64>,
    last_callback: Option<Instant>,
    latest_frame: Option<LatestFrame>,
    /// Wall-clock origin and frames emitted since, when not locked.
    origin: Option<(Instant, u64)>,
}

/// The display's refresh interval.
#[derive(Clone, Copy, Debug)]
struct Estimate {
    /// In seconds.
    interval: f64,
    /// How long the intervals it averages last together, up to [`AVERAGED`].
    span: f64,
}

/// The game and the display running together.
#[derive(Clone, Copy, Debug)]
struct Lock {
    /// The display's refresh interval, in seconds.
    refresh: f64,
    /// Refreshes that each frame is shown for.
    refreshes: f64,
}

/// The last display frame that showed a new frame of the game.
#[derive(Clone, Copy, Debug)]
struct LatestFrame {
    at: Instant,
    /// Callbacks since.
    callbacks: u32,
}

impl Pacing {
    pub fn new(fps: f64) -> Pacing {
        Pacing {
            fps,
            refresh: None,
            rejected: 0,
            previous: None,
            last_callback: None,
            latest_frame: None,
            origin: None,
        }
    }

    pub fn set_fps(&mut self, fps: f64) {
        self.fps = fps;
        self.origin = None;
    }

    /// How long the game shows a frame.
    pub fn frame_period(&self) -> Duration {
        video::frame_period(self.fps)
    }

    /// Forgets timing across a pause.
    pub fn restart(&mut self) {
        self.last_callback = None;
        self.latest_frame = None;
        self.previous = None;
        self.origin = None;
    }

    /// The display's rate, in game frames, over the game's while they are
    /// locked together.
    pub fn speed(&self) -> f64 {
        match self.lock() {
            Some(lock) => 1.0 / (lock.refreshes * lock.refresh * self.fps),
            None => 1.0,
        }
    }

    /// Frames to emulate for the display frame starting at `now`.
    pub fn frames_due(&mut self, now: Instant) -> u64 {
        if let Some(last) = self.last_callback.replace(now) {
            self.observe(now.duration_since(last).as_secs_f64());
        }
        if let Some(latest) = &mut self.latest_frame {
            latest.callbacks = latest.callbacks.saturating_add(1);
        }
        let due = match self.lock() {
            Some(lock) => {
                self.origin = None;
                u64::from(
                    self.latest_frame
                        .is_none_or(|latest| lock.is_over(latest, now)),
                )
            }
            None => self.due_on_the_wall_clock(now),
        };
        if due > 0 {
            self.latest_frame = Some(LatestFrame {
                at: now,
                callbacks: 0,
            });
        }
        due
    }

    fn due_on_the_wall_clock(&mut self, now: Instant) -> u64 {
        if !(self.fps.is_finite() && self.fps > 0.0) {
            return 1;
        }
        // The latest frame, shown while locked, lasts its time first.
        let start = self.latest_frame.map_or((now, 0), |latest| (latest.at, 1));
        let (origin, emitted) = *self.origin.get_or_insert(start);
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
        let previous = self.previous.replace(interval);
        // A gap of several refreshes (the compositor withheld callbacks)
        // says nothing about the rate; many in a row mean it changed.
        if let Some(estimate) = &mut self.refresh {
            if (estimate.interval * 0.5..estimate.interval * 1.5).contains(&interval) {
                self.rejected = 0;
                estimate.average(interval);
                return;
            }
            self.rejected += 1;
            if self.rejected < REJECTS_BEFORE_RESEED {
                return;
            }
        }
        // One interval alone may be a gap, as the first one is: the
        // compositor sends no callback until the game is shown.
        if let Some(previous) = previous
            && (interval - previous).abs() <= AGREEMENT * previous
        {
            self.rejected = 0;
            self.refresh = Some(Estimate {
                interval: f64::midpoint(previous, interval),
                span: previous + interval,
            });
        }
    }

    fn lock(&self) -> Option<Lock> {
        let refresh = self.refresh?.interval;
        let refreshes = (1.0 / (refresh * self.fps)).round().max(1.0);
        let ratio = refreshes * refresh * self.fps;
        ((ratio - 1.0).abs() <= LOCK_TOLERANCE).then_some(Lock { refresh, refreshes })
    }
}

impl Estimate {
    /// Takes one more interval into the average.
    fn average(&mut self, interval: f64) {
        self.span = (self.span + interval).min(AVERAGED).max(interval);
        self.interval += (interval - self.interval) * interval / self.span;
    }
}

impl Lock {
    /// Whether `latest` has been shown for its number of refreshes at `now`.
    /// A callback is at least one refresh, and more when the frame before it
    /// was drawn too late for the next one, which only the clock tells.
    fn is_over(self, latest: LatestFrame, now: Instant) -> bool {
        let elapsed = (now.duration_since(latest.at).as_secs_f64() / self.refresh).round();
        elapsed.max(f64::from(latest.callbacks)) >= self.refreshes
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn refreshes(frames: u32, hz: f64) -> Duration {
        Duration::from_secs_f64(f64::from(frames) / hz)
    }

    /// Callbacks come after their refresh, by up to this much.
    const LATENESS: f64 = 0.4e-3;

    /// The refreshes that show a new frame of a game at `fps`, out of
    /// `count` at `hz` whose callbacks come unevenly late. The refreshes that
    /// `missed` tells from the number since the last new frame have none.
    fn shown(fps: f64, hz: f64, count: u32, missed: impl Fn(u32) -> bool) -> (Vec<u32>, Pacing) {
        let start = Instant::now();
        let mut pacing = Pacing::new(fps);
        let mut random = 1u32;
        let mut shown = vec![];
        for i in 0..count {
            if shown.last().is_some_and(|last| missed(i - last)) {
                continue;
            }
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let late = LATENESS * f64::from(random >> 16) / f64::from(u16::MAX);
            let due = pacing.frames_due(start + refreshes(i, hz) + Duration::from_secs_f64(late));
            assert!(due <= 1, "{due} frames at once: {fps} fps at {hz} Hz");
            if due == 1 {
                shown.push(i);
            }
        }
        (shown, pacing)
    }

    /// For how many refreshes each frame is shown, from the second that the
    /// refresh estimate averages.
    fn holds(shown: &[u32]) -> Vec<u32> {
        let holds = shown.windows(2).map(|pair| pair[1] - pair[0]);
        holds.skip(60).collect()
    }

    #[test]
    fn a_display_at_a_multiple_of_the_game_s_rate_shows_every_frame_as_long() {
        for (fps, hz, refreshes) in [
            (50.0, 50.0, 1),
            (60.0, 60.0, 1),
            (59.7275, 60.0, 1),
            (50.0, 100.0, 2),
            (60.0, 120.0, 2),
            (60.0988, 120.0, 2),
            (59.7275, 120.0, 2),
            (59.7275, 119.88, 2),
            (59.7275, 180.0, 3),
            (60.0, 240.0, 4),
            (60.0988, 240.0, 4),
            (59.7275, 240.0, 4),
        ] {
            let (shown, pacing) = shown(fps, hz, 7200, |_| false);
            let holds = holds(&shown);
            assert!(
                holds.len() > 1000 && holds.iter().all(|&h| h == refreshes),
                "{fps} fps at {hz} Hz: {holds:?}"
            );
            let speed = hz / (f64::from(refreshes) * fps);
            assert!(
                (pacing.speed() - speed).abs() < 2e-3,
                "{fps} fps at {hz} Hz: {}, not {speed}",
                pacing.speed()
            );
        }
    }

    #[test]
    fn a_display_at_no_multiple_of_the_game_s_rate_keeps_the_game_s_rate() {
        for (fps, hz) in [
            (50.0, 60.0),
            (60.0, 75.0),
            (60.0, 90.0),
            (60.0, 144.0),
            (59.7275, 144.0),
            (60.0, 165.0),
        ] {
            let (shown, pacing) = shown(fps, hz, 7200, |_| false);
            let expected = 7200.0 / hz * fps;
            assert!(
                (shown.len() as f64 - expected).abs() <= 2.0,
                "{fps} fps at {hz} Hz: {} frames, not {expected}",
                shown.len()
            );
            let (short, long) = ((hz / fps).floor() as u32, (hz / fps).ceil() as u32);
            assert!(
                holds(&shown).iter().all(|h| (short..=long).contains(h)),
                "{fps} fps at {hz} Hz: {shown:?}"
            );
            assert_eq!(pacing.speed(), 1.0, "{fps} fps at {hz} Hz");
        }
    }

    #[test]
    fn a_frame_drawn_too_late_for_the_next_refresh_is_shown_no_longer() {
        // Emulating takes more than one refresh, so the one after each new
        // frame has no callback.
        for fps in [59.7275, 60.0, 60.0988] {
            let (shown, _) = shown(fps, 240.0, 7200, |since| since == 1);
            let holds = holds(&shown);
            assert!(holds.iter().all(|&h| h == 4), "{fps} fps: {holds:?}");
        }
    }

    #[test]
    fn a_game_that_stops_following_the_display_ends_its_latest_frame_first() {
        let start = Instant::now();
        let mut pacing = Pacing::new(60.0);
        let mut i = 0;
        while pacing.frames_due(start + refreshes(i, 120.0)) == 0 || i < 60 {
            i += 1;
        }
        pacing.set_fps(50.0);
        let due: Vec<u64> = (i + 1..i + 4)
            .map(|i| pacing.frames_due(start + refreshes(i, 120.0)))
            .collect();
        assert_eq!(due, [0, 0, 1]);
    }

    #[test]
    fn a_game_resumed_on_a_faster_display_shows_a_frame_at_once() {
        let start = Instant::now();
        let mut pacing = Pacing::new(60.0);
        let mut i = 0;
        while pacing.frames_due(start + refreshes(i, 120.0)) == 0 || i < 60 {
            i += 1;
        }
        pacing.restart();
        assert_eq!(pacing.frames_due(start + refreshes(i + 1, 120.0)), 1);
    }

    #[test]
    fn a_game_shown_long_after_its_first_frame_locks_from_the_third_refresh() {
        let start = Instant::now();
        let shown = start + Duration::from_millis(300);
        let mut pacing = Pacing::new(59.7275);
        pacing.frames_due(start);
        for i in 0..3 {
            pacing.frames_due(shown + refreshes(i, 60.0));
        }
        assert!((pacing.speed() - 60.0 / 59.7275).abs() < 1e-3);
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
