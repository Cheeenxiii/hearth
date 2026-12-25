//! How many emulated frames each displayed frame shows.
//!
//! When a whole number of the display's refreshes lasts as long as one of the
//! game's frames, within [`LOCK_TOLERANCE`], every frame is shown for exactly
//! that many: motion is perfectly even, as on the original hardware, and the
//! game runs at the display's rate, with audio resampled to match. Otherwise
//! frames are emitted at the game's own rate on the wall clock, which holds
//! some a refresh longer than others, the best a fixed refresh rate allows.
//!
//! The rate is the one the compositor reports for the display. It cannot be
//! told from the callbacks: the compositor answers a frame that comes after a
//! refresh at once, so their spacing depends on how long emulation takes. They
//! only tell which refresh the display is at.

use std::time::{Duration, Instant};

use crate::video;

/// Largest relative difference between the game's frame and a whole number of
/// refreshes at which the game follows the display.
pub const LOCK_TOLERANCE: f64 = 0.01;
/// Frames the clock may owe before the debt is forgiven: after a stall, the
/// game resumes instead of racing to catch up.
const MAX_CATCH_UP: u64 = 3;
/// Callbacks over which the instant of the refreshes is averaged. It bounds
/// how far a display off its reported rate is followed: by half a refresh in
/// as many callbacks, 0.2 %, or 0.1 % at 120 Hz, where only every second one
/// counts. The audio's own controller absorbs more. Further off, the game
/// keeps to the reported rate.
const AVERAGED: u32 = 256;

#[derive(Debug)]
pub struct Pacing {
    fps: f64,
    /// The display's refreshes per second, if the compositor told them.
    refresh_rate: Option<f64>,
    /// When the latest new frame was due.
    latest: Option<Instant>,
    /// Counts from `latest` when it is made, and lasts until a rate changes.
    clock: Option<Clock>,
}

/// What tells when the next frame is due.
#[derive(Debug)]
enum Clock {
    Display(Refreshes),
    Wall {
        origin: Instant,
        /// Frames emitted since `origin`, the one at it included.
        emitted: u64,
    },
}

/// The refreshes of a display that the game follows, numbered from the one at
/// which the first frame was due.
#[derive(Debug)]
struct Refreshes {
    /// Refreshes per second.
    rate: f64,
    /// Refreshes that each frame is shown for.
    hold: u64,
    origin: Instant,
    /// When refresh 0 was, in refreshes after `origin`.
    phase: f64,
    /// Callbacks that `phase` averages, up to [`AVERAGED`].
    averaged: u32,
    /// `phase` as the last callback tells it, averaged once `current` is over.
    observed: Option<f64>,
    /// The refresh of the last callback.
    current: u64,
    /// The refresh at which the latest frame was due.
    shown: u64,
    /// Whether the last callback had no frame due.
    idle: bool,
}

impl Pacing {
    pub fn new(fps: f64) -> Pacing {
        Pacing {
            fps,
            refresh_rate: None,
            latest: None,
            clock: None,
        }
    }

    pub fn set_fps(&mut self, fps: f64) {
        self.fps = fps;
        self.clock = None;
    }

    /// Follows the display that the game is shown on, whose rate is `None`
    /// when it is not known.
    pub fn set_refresh_rate(&mut self, refresh_rate: Option<f64>) {
        if self.refresh_rate != refresh_rate {
            self.refresh_rate = refresh_rate;
            self.clock = None;
        }
    }

    /// How long the game shows a frame.
    pub fn frame_period(&self) -> Duration {
        video::frame_period(self.fps)
    }

    /// Forgets timing across a pause.
    pub fn restart(&mut self) {
        self.latest = None;
        self.clock = None;
    }

    /// The display's rate, in game frames, over the game's while they are
    /// locked together.
    pub fn speed(&self) -> f64 {
        self.lock()
            .map_or(1.0, |(rate, hold)| rate / (hold as f64 * self.fps))
    }

    /// The frames of the game that the display shows in a second when none is late: one
    /// slower than the game passes over some.
    pub fn shown_rate(&self) -> f64 {
        match (self.lock(), self.refresh_rate) {
            (Some((rate, hold)), _) => rate / hold as f64,
            (None, Some(rate)) => rate.min(self.fps),
            (None, None) => self.fps,
        }
    }

    /// Frames to emulate for the display frame starting at `now`.
    pub fn frames_due(&mut self, now: Instant) -> u64 {
        if !(self.fps.is_finite() && self.fps > 0.0) {
            return 1;
        }
        let due = self.latest.map(|latest| {
            let lock = self.lock();
            let clock = self.clock.get_or_insert_with(|| match lock {
                Some((rate, hold)) => Clock::Display(Refreshes::new(rate, hold, latest)),
                None => Clock::Wall {
                    origin: latest,
                    emitted: 1,
                },
            });
            match clock {
                Clock::Display(refreshes) => refreshes.frames_due(now),
                Clock::Wall { origin, emitted } => {
                    let elapsed = now.duration_since(*origin).as_secs_f64();
                    let due = ((elapsed * self.fps) as u64 + 1).saturating_sub(*emitted);
                    *emitted += due;
                    due
                }
            }
        });
        match due {
            Some(due @ 0..=MAX_CATCH_UP) => {
                if due > 0 {
                    self.latest = Some(now);
                }
                due
            }
            None | Some(_) => {
                self.latest = Some(now);
                self.clock = None;
                1
            }
        }
    }

    /// The display's rate and the refreshes that each frame is shown for,
    /// when the game can follow it.
    fn lock(&self) -> Option<(f64, u64)> {
        let rate = self.refresh_rate?;
        let hold = (rate / self.fps).round().max(1.0);
        let ratio = hold * self.fps / rate;
        ((ratio - 1.0).abs() <= LOCK_TOLERANCE).then_some((rate, hold as u64))
    }
}

impl Refreshes {
    fn new(rate: f64, hold: u64, origin: Instant) -> Refreshes {
        Refreshes {
            rate,
            hold,
            origin,
            phase: 0.0,
            averaged: 0,
            observed: None,
            current: 0,
            shown: 0,
            idle: false,
        }
    }

    /// Frames due at the callback at `now`.
    fn frames_due(&mut self, now: Instant) -> u64 {
        self.reach(now);
        let due = (self.current - self.shown) / self.hold;
        self.shown += due * self.hold;
        self.idle = due == 0;
        due
    }

    /// Finds the refresh of the callback at `now`.
    fn reach(&mut self, now: Instant) {
        let elapsed = now.duration_since(self.origin).as_secs_f64() * self.rate;
        let position = (elapsed - self.phase).max(0.0);
        let (begun, nearest) = (position as u64, position.round() as u64);
        // The callback after one with nothing to emulate waited for its
        // refresh. Another may come late, up to the next refresh, but each
        // refresh has one: a second in the same is early for the next.
        let refresh = if self.idle || begun <= self.current {
            nearest
        } else {
            begun
        };
        if refresh <= self.current {
            // The display does not wait for its refreshes, so the callbacks of
            // this one do not tell when it was.
            self.observed = None;
            return;
        }
        self.current = refresh;
        if let Some(phase) = self.observed.take() {
            self.averaged = (self.averaged + 1).min(AVERAGED);
            self.phase += (phase - self.phase) / f64::from(self.averaged);
        }
        // With a frame at every refresh no callback is idle, and those of a
        // game that keeps up are all in time.
        if self.idle || self.hold == 1 {
            self.observed = Some(elapsed - position.round());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// A display and the compositor's callbacks for it, as
    /// `hearth-compositor` sends them: with each frame it renders, which it
    /// does as soon as the game commits when the frame before is on the
    /// display, and else once it is. A refresh with nothing new has none.
    struct Display {
        /// Refreshes per second.
        hz: f64,
        /// Longest time, in seconds, by which an event of a refresh is late.
        jitter: f64,
        random: u32,
        /// The refresh that shows the frame rendered last.
        showing: u64,
    }

    impl Display {
        fn new(hz: f64, jitter: f64) -> Display {
            Display {
                hz,
                jitter,
                random: 1,
                showing: 0,
            }
        }

        /// The instant of the callback for a frame committed at `commit`, in
        /// seconds. [`Display::showing`] is then the refresh that shows it.
        fn callback(&mut self, commit: f64) -> f64 {
            self.random = self
                .random
                .wrapping_mul(1_664_525)
                .wrapping_add(1_013_904_223);
            let late = self.jitter * f64::from(self.random >> 16) / f64::from(u16::MAX);
            let shown = self.showing as f64 / self.hz + late;
            if commit < shown {
                self.showing += 1;
                return shown;
            }
            self.showing = self.showing.max((commit * self.hz) as u64) + 1;
            commit
        }
    }

    /// Longest lateness of a refresh's event on a fast display, in seconds. At
    /// 240 Hz, a frame that takes 1.9 refreshes to emulate still makes the
    /// second one: later, the display itself would show it for longer.
    const JITTER: f64 = 0.3e-3;

    /// Time to draw and commit a frame, in seconds.
    const DRAWING: f64 = 50e-6;

    /// A game that plays on a display.
    struct Play {
        pacing: Pacing,
        start: Instant,
        /// Seconds since `start` of the next callback.
        now: f64,
        /// Seconds that emulating a frame takes.
        emulation: f64,
        /// Frames emulated.
        frames: u64,
    }

    impl Play {
        fn new(fps: f64, emulation: f64) -> Play {
            Play {
                pacing: Pacing::new(fps),
                start: Instant::now(),
                now: 0.0,
                emulation,
                frames: 0,
            }
        }

        /// Plays for `seconds` on `display`, which reports `reported`
        /// refreshes per second. Returns the refreshes at which a new frame
        /// appears.
        fn on(&mut self, display: &mut Display, reported: f64, seconds: f64) -> Vec<u64> {
            let end = self.now + seconds;
            let mut shown = vec![];
            self.pacing.set_refresh_rate(Some(reported));
            while self.now < end {
                let due = self
                    .pacing
                    .frames_due(self.start + Duration::from_secs_f64(self.now));
                self.frames += due;
                let commit = self.now + due as f64 * self.emulation + DRAWING;
                self.now = display.callback(commit);
                if due > 0 {
                    shown.push(display.showing);
                }
            }
            shown
        }
    }

    /// For how many refreshes each frame is shown.
    fn holds(shown: &[u64]) -> Vec<u64> {
        shown.windows(2).map(|pair| pair[1] - pair[0]).collect()
    }

    const RATES: [f64; 3] = [60.0, 59.7275, 60.0988];
    /// How long emulating a frame takes, in refreshes.
    const EMULATION: [f64; 5] = [0.5, 1.05, 1.2, 1.5, 1.9];

    #[test]
    fn a_display_at_a_multiple_of_the_game_s_rate_shows_every_frame_as_long() {
        for (hz, jitter) in [
            (60.0, 0.0),
            (60.0, 3e-3),
            (120.0, 0.0),
            (120.0, JITTER),
            (240.0, 0.0),
            (240.0, JITTER),
        ] {
            for fps in RATES {
                for emulation in EMULATION {
                    let hold = (hz / 60.0) as u64;
                    let mut play = Play::new(fps, emulation / hz);
                    let shown = play.on(&mut Display::new(hz, jitter), hz, 60.0);
                    let case = format!(
                        "{fps} fps at {hz} Hz, {emulation} refreshes to emulate, {jitter} s late"
                    );
                    assert_eq!(play.pacing.speed(), hz / (hold as f64 * fps), "{case}");
                    // A game that takes longer than its frames last cannot
                    // show each for as long.
                    if emulation < hold as f64 {
                        let holds = holds(&shown[10..]);
                        assert!(
                            holds.len() > 3500 && holds.iter().all(|&h| h == hold),
                            "{case}: {holds:?}"
                        );
                    }
                }
            }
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
            let mut play = Play::new(fps, 1e-3);
            let shown = play.on(&mut Display::new(hz, JITTER), hz, 60.0);
            assert!(
                (play.frames as f64 - 60.0 * fps).abs() <= 2.0,
                "{fps} fps at {hz} Hz: {} frames",
                play.frames
            );
            let (short, long) = ((hz / fps).floor() as u64, (hz / fps).ceil() as u64);
            assert!(
                holds(&shown[10..])
                    .iter()
                    .all(|h| (short..=long).contains(h)),
                "{fps} fps at {hz} Hz: {shown:?}"
            );
            assert_eq!(play.pacing.speed(), 1.0, "{fps} fps at {hz} Hz");
        }
    }

    #[test]
    fn a_game_that_keeps_up_is_shown_at_the_rate_told() {
        for (fps, hz) in [
            (60.0, 60.0),
            (59.94, 60.0),
            (60.0, 144.0),
            (60.0, 240.0),
            (60.0, 50.0),
            (60.0, 30.0),
            (50.0, 60.0),
        ] {
            let mut play = Play::new(fps, 1e-3);
            let shown = play.on(&mut Display::new(hz, 0.0), hz, 60.0).len() as f64;
            let told = 60.0 * play.pacing.shown_rate();
            assert!(
                (shown - told).abs() <= 2.0,
                "{fps} fps at {hz} Hz: {shown} frames, {told} told"
            );
            // One that takes a frame and a half for each does not.
            let mut play = Play::new(fps, 1.5 / fps);
            let shown = play.on(&mut Display::new(hz, 0.0), hz, 60.0).len() as f64;
            assert!(shown < told * 0.95, "{fps} fps at {hz} Hz: {shown} frames");
        }
    }

    #[test]
    fn a_frame_that_takes_long_to_emulate_delays_no_other() {
        for (hz, emulation) in [(60.0, 1.6), (120.0, 2.6), (240.0, 4.6)] {
            let hold = (hz / 60.0) as u64;
            let mut display = Display::new(hz, JITTER);
            let mut play = Play::new(60.0, 0.3 / hz);
            play.on(&mut display, hz, 1.0);
            play.emulation = emulation / hz;
            while play.on(&mut display, hz, 0.5 / hz).is_empty() {}
            play.emulation = 0.3 / hz;
            let holds = holds(&play.on(&mut display, hz, 1.0));
            assert!(
                holds[1..].iter().all(|&h| h == hold),
                "at {hz} Hz: {holds:?}"
            );
        }
    }

    #[test]
    fn a_display_slightly_off_its_reported_rate_is_followed() {
        for reported in [60.0, 120.0, 240.0] {
            for error in [-1e-4, 1e-4] {
                let hold = (reported / 60.0) as u64;
                let hz = reported * (1.0 + error);
                let mut play = Play::new(60.0, 0.5 / hz);
                let shown = play.on(&mut Display::new(hz, JITTER), reported, 600.0);
                assert!(
                    holds(&shown[10..]).iter().all(|&h| h == hold),
                    "{hz} Hz reported as {reported}"
                );
            }
        }
    }

    #[test]
    fn a_display_far_from_its_reported_rate_keeps_the_game_s_rate() {
        // A virtual display may be slower than it says, or not wait at all:
        // a callback then comes as soon as the game commits.
        for (hz, reported) in [
            (56.0, 60.0),
            (59.0, 60.0),
            (75.0, 60.0),
            (1000.0, 60.0),
            (1000.0, 120.0),
            (1e6, 60.0),
            (1e6, 120.0),
        ] {
            for emulation in [0.1e-3, 4e-3, 8e-3, 12e-3] {
                let mut play = Play::new(60.0, emulation);
                play.on(&mut Display::new(hz, 0.0), reported, 60.0);
                assert!(
                    (play.frames as f64 - 3600.0).abs() <= 3600.0 * 0.5 / f64::from(AVERAGED),
                    "{hz} Hz reported as {reported}, {emulation} s to emulate: {} frames",
                    play.frames
                );
            }
        }
    }

    #[test]
    fn a_game_that_changes_display_is_shown_evenly_within_half_a_second() {
        for (from, to) in [
            (60.0, 120.0),
            (75.0, 60.0),
            (90.0, 120.0),
            (120.0, 240.0),
            (120.0, 60.0),
        ] {
            for emulation in [0.5, 0.9, 1.9] {
                let hold = (to / 60.0) as u64;
                if emulation > hold as f64 {
                    continue;
                }
                let mut play = Play::new(59.7275, emulation / to);
                play.on(&mut Display::new(from, JITTER), from, 5.0);
                let mut display = Display::new(to, JITTER);
                display.showing = (play.now * to) as u64;
                play.on(&mut display, to, 0.5);
                assert_eq!(play.pacing.speed(), to / (hold as f64 * 59.7275));
                let holds = holds(&play.on(&mut display, to, 10.0));
                assert!(
                    holds.iter().all(|&h| h == hold),
                    "{from} to {to} Hz, {emulation} refreshes to emulate: {holds:?}"
                );
            }
        }
    }

    #[test]
    fn a_game_on_a_display_of_unknown_rate_keeps_its_own() {
        let start = Instant::now();
        let mut pacing = Pacing::new(50.0);
        let frames: u64 = (0..600)
            .map(|i| pacing.frames_due(start + Duration::from_secs_f64(f64::from(i) / 60.0)))
            .sum();
        assert!((499..=501).contains(&frames), "{frames} frames");
        assert_eq!(pacing.speed(), 1.0);
    }

    #[test]
    fn a_game_that_stops_following_the_display_ends_its_latest_frame_first() {
        let start = Instant::now();
        let at = |i: u32| start + Duration::from_secs_f64(f64::from(i) / 120.0);
        let mut pacing = Pacing::new(60.0);
        pacing.set_refresh_rate(Some(120.0));
        assert_eq!(pacing.frames_due(at(0)), 1);
        pacing.set_fps(50.0);
        assert_eq!([1, 2, 3].map(|i| pacing.frames_due(at(i))), [0, 0, 1]);
    }

    #[test]
    fn a_resumed_game_shows_a_frame_at_once() {
        let start = Instant::now();
        let mut pacing = Pacing::new(60.0);
        pacing.set_refresh_rate(Some(120.0));
        assert_eq!(pacing.frames_due(start), 1);
        pacing.restart();
        assert_eq!(pacing.frames_due(start + Duration::from_millis(8)), 1);
    }

    #[test]
    fn a_stall_is_not_caught_up() {
        for refresh_rate in [None, Some(50.0), Some(75.0)] {
            let start = Instant::now();
            let mut pacing = Pacing::new(50.0);
            pacing.set_refresh_rate(refresh_rate);
            pacing.frames_due(start);
            assert_eq!(pacing.frames_due(start + Duration::from_secs(2)), 1);
            assert_eq!(pacing.frames_due(start + Duration::from_millis(2020)), 1);
        }
    }
}
