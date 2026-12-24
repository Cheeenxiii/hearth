//! What tells whether a game keeps up: the frames it was late for, and the time that the
//! GPU, or else the processor, took for them.

use std::collections::HashMap;
use std::fs;
use std::time::{Duration, Instant};

use super::Scale;

/// Play left out when a game starts, and when it comes back: the caches are cold, and the
/// clocks of the GPU have not risen.
const START: Duration = Duration::from_secs(10);
const RETURN: Duration = Duration::from_secs(2);
/// The play that is judged as one.
const STRETCH: Duration = Duration::from_secs(15);
/// The part of its frames that a stretch may miss: single ones, for a shader compiled or a
/// file read, do not tell of the size of the picture.
const MISSED: f64 = 0.05;
/// The part of the game's time from which the GPU, or the busiest thread of the processor, is
/// what is late. The host and the compositor draw with the GPU too.
const GPU_BUSY: f64 = 0.75;
const THREAD_BUSY: f64 = 0.9;
/// The part of a frame that the next level may take, foreseen from the number of its pixels.
const ROOM: f64 = 0.6;
/// The part of the frames, the lightest ones, that must have that room.
const NEARLY_ALL: f64 = 0.95;

/// How a stretch of play went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stretch {
    /// In time, and the GPU would draw the next level in time too.
    Spare,
    Steady,
    /// Late because of the GPU.
    GpuLate,
    /// Late because of something else, which no level makes up for.
    Late,
}

/// Follows the frames of a game as they are played.
#[derive(Debug)]
pub struct Meter {
    /// How long the game shows a frame.
    period: Duration,
    /// How many times more pixels the next level has, if there is one.
    growth: Option<f64>,
    /// Play to leave out first.
    left_out: Duration,
    /// When that, or the stretch in progress, began.
    since: Option<Instant>,
    /// Frames of the stretch in progress: those emulated, and those shown.
    played: u64,
    shown: u64,
    drawn: Vec<Duration>,
    threads: Option<Threads>,
}

impl Meter {
    /// Follows a game that starts at the level `scale`, below `next`.
    pub fn new(period: Duration, scale: Scale, next: Option<Scale>) -> Meter {
        Meter {
            period,
            growth: next.map(|next| (f64::from(next) / f64::from(scale)).powi(2)),
            left_out: START,
            since: None,
            played: 0,
            shown: 0,
            drawn: Vec::new(),
            threads: None,
        }
    }

    pub fn set_period(&mut self, period: Duration) {
        self.period = period;
        self.begin_stretch(None);
    }

    /// The game comes back from a pause.
    pub fn resumed(&mut self) {
        self.left_out = self.left_out.max(RETURN);
        self.begin_stretch(None);
    }

    /// The GPU took `time` for a frame.
    pub fn drew(&mut self, time: Duration) {
        if self.left_out.is_zero() {
            self.drawn.push(time);
        }
    }

    /// The game ran `played` frames at `now` to show the last of them. In time, it shows `rate`
    /// of them a second. Returns how a stretch went when it ends.
    pub fn frames(&mut self, played: u64, rate: f64, now: Instant) -> Option<Stretch> {
        let elapsed = now.duration_since(*self.since.get_or_insert(now));
        if !self.left_out.is_zero() {
            if elapsed >= self.left_out {
                self.left_out = Duration::ZERO;
                self.begin_stretch(Some(now));
            }
            return None;
        }
        self.played += played;
        self.shown += u64::from(played > 0);
        if elapsed < STRETCH {
            return None;
        }
        let stretch = self.judge(elapsed, rate, now);
        self.begin_stretch(Some(now));
        Some(stretch)
    }

    fn begin_stretch(&mut self, since: Option<Instant>) {
        self.since = since;
        self.played = 0;
        self.shown = 0;
        self.drawn.clear();
        self.threads = since.and_then(Threads::read);
    }

    fn judge(&mut self, elapsed: Duration, rate: f64, now: Instant) -> Stretch {
        let period = self.period.as_secs_f64();
        // Without the time of most frames, the GPU is one that cannot tell.
        let timed = self.drawn.len() as u64 * 2 >= self.played;
        if (self.shown as f64) < elapsed.as_secs_f64() * rate * (1.0 - MISSED) {
            let gpu_late = if timed {
                let total: Duration = self.drawn.iter().sum();
                total.as_secs_f64() / self.drawn.len() as f64 >= period * GPU_BUSY
            } else {
                self.threads
                    .as_ref()
                    .and_then(|threads| threads.busiest_until(&Threads::read(now)?))
                    .is_some_and(|busiest| busiest < THREAD_BUSY)
            };
            return if gpu_late {
                Stretch::GpuLate
            } else {
                Stretch::Late
            };
        }
        let Some(growth) = self.growth.filter(|_| timed) else {
            return Stretch::Steady;
        };
        self.drawn.sort_unstable();
        let index = (self.drawn.len() as f64 * NEARLY_ALL) as usize;
        let heavy = self.drawn.get(index).or(self.drawn.last());
        if heavy.is_some_and(|heavy| heavy.as_secs_f64() * growth <= period * ROOM) {
            Stretch::Spare
        } else {
            Stretch::Steady
        }
    }
}

/// The time that the processor gave each thread of the process, at an instant.
#[derive(Debug)]
struct Threads {
    at: Instant,
    ran: HashMap<String, Duration>,
}

impl Threads {
    fn read(at: Instant) -> Option<Threads> {
        let ran = fs::read_dir("/proc/self/task")
            .ok()?
            .filter_map(|thread| {
                let thread = thread.ok()?;
                // A thread that ended is left out. The first number is the time it ran.
                let times = fs::read_to_string(thread.path().join("schedstat")).ok()?;
                let nanoseconds = times.split_ascii_whitespace().next()?.parse().ok()?;
                let id = thread.file_name().into_string().ok()?;
                Some((id, Duration::from_nanos(nanoseconds)))
            })
            .collect::<HashMap<_, _>>();
        (!ran.is_empty()).then_some(Threads { at, ran })
    }

    /// The part of the time until `later` that the thread that ran the most ran.
    fn busiest_until(&self, later: &Threads) -> Option<f64> {
        let elapsed = later.at.duration_since(self.at).as_secs_f64();
        later
            .ran
            .iter()
            .map(|(id, ran)| ran.saturating_sub(self.ran.get(id).copied().unwrap_or_default()))
            .max()
            .map(|ran| ran.as_secs_f64() / elapsed)
            .filter(|part| part.is_finite())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERIOD: Duration = Duration::from_micros(16_667);
    /// What the GPU of these games takes in milliseconds, or `None` for one that cannot tell.
    type Gpu = Option<f64>;

    /// Plays `seconds` of a game at level 2 of 3, which misses `missed` of the 60 frames of each
    /// second, and returns the stretches.
    fn play(seconds: u32, missed: u64, gpu: impl Fn(u32) -> Gpu) -> Vec<Stretch> {
        let mut meter = Meter::new(PERIOD, 2, Some(3));
        let start = Instant::now();
        (0..seconds * 60)
            .filter_map(|frame| {
                if let Some(time) = gpu(frame) {
                    meter.drew(Duration::from_secs_f64(time / 1000.0));
                }
                let played = u64::from(u64::from(frame % 60) >= missed);
                meter.frames(played, 60.0, start + PERIOD * frame)
            })
            .collect()
    }

    #[test]
    fn the_start_is_left_out_and_the_rest_judged_in_stretches() {
        assert_eq!(play(24, 0, |_| Some(1.0)), []);
        assert_eq!(play(56, 0, |_| Some(1.0)), [Stretch::Spare; 3]);
    }

    /// From two to three times the console's size takes 2.25 times the pixels, so 4.4 ms
    /// become 60 % of a frame.
    #[test]
    fn there_is_time_to_spare_when_the_next_level_would_fit() {
        assert_eq!(play(26, 0, |_| Some(4.4)), [Stretch::Spare]);
        assert_eq!(play(26, 0, |_| Some(4.5)), [Stretch::Steady]);
        // A game that draws every other frame is judged by those it draws.
        let halved = |frame| Some(if frame % 2 == 0 { 0.1 } else { 5.0 });
        assert_eq!(play(26, 0, halved), [Stretch::Steady]);
        assert_eq!(play(26, 0, |_| None), [Stretch::Steady]);
        let mut last = Meter::new(PERIOD, 3, None);
        let start = Instant::now();
        let stretches: Vec<Stretch> = (0..26 * 60)
            .filter_map(|frame| {
                last.drew(Duration::from_millis(1));
                last.frames(1, 60.0, start + PERIOD * frame)
            })
            .collect();
        assert_eq!(stretches, [Stretch::Steady]);
    }

    #[test]
    fn late_frames_are_the_gpu_s_only_when_it_is_busy() {
        assert_eq!(play(26, 20, |_| Some(15.0)), [Stretch::GpuLate]);
        assert_eq!(play(26, 20, |_| Some(5.0)), [Stretch::Late]);
        // Two frames of sixty are shaders compiled and files read.
        assert_eq!(play(26, 2, |_| Some(15.0)), [Stretch::Steady]);
        assert_eq!(play(26, 4, |_| Some(15.0)), [Stretch::GpuLate]);
    }

    #[test]
    fn a_gpu_that_cannot_tell_is_late_when_no_thread_is_busy() {
        let thread = |id: &str, ran| (id.to_owned(), Duration::from_millis(ran));
        let at = Instant::now();
        let before = Threads {
            at,
            ran: HashMap::from([thread("1", 500), thread("2", 9_000)]),
        };
        let after = Threads {
            at: at + Duration::from_secs(1),
            ran: HashMap::from([thread("1", 1_450), thread("2", 9_100), thread("3", 200)]),
        };
        assert_eq!(before.busiest_until(&after), Some(0.95));
        // This process sleeps through it all.
        assert!(Threads::read(at).is_some());
        assert_eq!(play(26, 20, |_| None).len(), 1);
    }

    #[test]
    fn a_pause_starts_the_stretch_again() {
        let mut meter = Meter::new(PERIOD, 1, Some(2));
        let start = Instant::now();
        let mut stretches = 0;
        for second in 0..120 {
            if second % 14 == 0 {
                meter.resumed();
            }
            let now = start + Duration::from_secs(second);
            stretches += meter.frames(1, 60.0, now).iter().count();
        }
        assert_eq!(stretches, 0);
    }

    /// A game so slow that most of its frames are given up is judged as soon as another.
    #[test]
    fn a_stretch_lasts_as_long_for_the_slowest_game() {
        let mut meter = Meter::new(PERIOD, 2, Some(3));
        let start = Instant::now();
        let stretches: Vec<Stretch> = (0..4 * 26)
            .filter_map(|frame| {
                meter.drew(Duration::from_millis(250));
                meter.frames(1, 60.0, start + Duration::from_millis(250) * frame)
            })
            .collect();
        assert_eq!(stretches, [Stretch::GpuLate]);
    }
}
