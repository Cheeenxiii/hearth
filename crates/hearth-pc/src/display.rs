//! The size of the display that a game is offered
//! ([ADR 0048](../../../docs/adr/0048-what-a-machine-can-run.md)): what the console sustained the
//! last times, or else what the power of its GPU allows. The game keeps every setting of its own.

use std::path::Path;
use std::time::{Duration, Instant};

use hearth_engine::control::Speed;
use hearth_engine::levels::{GpuPower, Machine, Memory, Play, Scale, Stretch};

use crate::compositor::Size;
use crate::gpu::{Usage, Work};

/// The heights that a game is offered below that of the real display.
const HEIGHTS: [u32; 4] = [720, 1080, 1440, 2160];
/// Such a height is offered only when it is this much smaller than the real one, or it would
/// change little and give the game an unusual size.
const SMALLER: f64 = 0.8;
/// The height that a first start does not go beyond, if one that is offered reaches it.
const FIRST: u32 = 1080;

/// How often play is judged.
pub const STRETCH: Duration = Duration::from_secs(15);
/// Play left out when a game starts, and when it comes back from a pause.
const START: Duration = Duration::from_secs(10);
const RETURN: Duration = Duration::from_secs(2);
/// The pictures in a second under which a game is late. One that limits itself to 30 is not.
const LATE: f64 = 28.0;
/// Those under which a game that is not known to work the GPU shows no play: it loads.
const LOADING: f64 = 5.0;
/// The part of the time from which the GPU is what makes a game late. The compositor uses it
/// too.
const BUSY: f64 = 0.75;
/// The part of the time that the GPU may work at the next size, foreseen from its pixels.
const ROOM: f64 = 0.6;

/// The heights that a game can be offered on the display `real`, from the smallest.
fn heights(real: Size) -> Vec<Scale> {
    let enough = f64::from(real.1) * SMALLER;
    HEIGHTS
        .into_iter()
        .filter(|&height| f64::from(height) <= enough)
        .chain([real.1])
        .collect()
}

/// The height that a game never played is offered: the largest of `heights` whose pixels, which
/// take `pixel_power` thousands of operations a second each, leave the GPU a wide margin.
/// Without the GPU's power, the smallest.
fn first(heights: &[Scale], real: Size, pixel_power: u32, gpu: GpuPower) -> Scale {
    let ceiling = heights
        .iter()
        .find(|&&height| height >= FIRST)
        .or(heights.last());
    let pixels = |height: Scale| {
        let width = u64::from(real.0) * u64::from(height) / u64::from(real.1.max(1));
        width * u64::from(height)
    };
    heights
        .iter()
        .take_while(|height| ceiling.is_none_or(|ceiling| *height <= ceiling))
        .filter(|&&height| gpu.draws(pixels(height), pixel_power))
        .last()
        .or(heights.first())
        .map_or(real.1, |&height| height)
}

/// The size offered to the game that is played, measured for that of its next start.
pub struct Display {
    /// The real display.
    real: Size,
    memory: Memory,
    play: Play,
    meter: Meter,
    /// The game runs, or has run.
    started: bool,
}

/// What the choice of a size depends on.
pub struct Console<'a> {
    pub display: Size,
    /// What the GPU and its driver call themselves.
    pub gpu: String,
    pub gpu_power: GpuPower,
    /// What a pixel of a game takes, in thousands of operations a second.
    pub pixel_power: u32,
    /// Which Proton runs the game.
    pub proton: String,
    /// The engine's cache.
    pub cache: &'a Path,
}

impl Display {
    /// Chooses the size for this start of `game`.
    pub fn choose(console: &Console, game: &Path) -> Display {
        let heights = heights(console.display);
        let machine = Machine {
            system: "pc".to_owned(),
            gpu: console.gpu.clone(),
            build: console.proton.clone(),
            pictures: vec![console.display],
        };
        let mut memory = Memory::open(
            Some(console.cache),
            machine,
            game.to_string_lossy().into_owned(),
        );
        let reported = first(
            &heights,
            console.display,
            console.pixel_power,
            console.gpu_power,
        );
        let play = memory.start(&heights, reported);
        let height = play.scale();
        let next = heights.into_iter().find(|&next| next > height);
        tracing::info!(
            height,
            reported,
            display = ?console.display,
            "size of display chosen"
        );
        Display {
            real: console.display,
            memory,
            play,
            meter: Meter {
                growth: next.map(|next| (f64::from(next) / f64::from(height)).powi(2)),
                from: Instant::now(),
                console_busy: false,
                latest: None,
            },
            started: false,
        }
    }

    /// The height to offer, unless the game gets the real display.
    pub fn offered(&self) -> Option<u32> {
        Some(self.play.scale()).filter(|&height| height != self.real.1)
    }

    /// The game starts. Until its end is known, this start counts against the size.
    pub fn started(&mut self) {
        self.started = true;
        self.memory.keep(&self.play);
        self.meter.from = Instant::now() + START;
    }

    /// `frames` pictures of the game were shown up to `now`, on the display `real`, and its
    /// programs had used the GPU as `usage` says. Returns whether the console keeps up with the
    /// game, if that can be told.
    pub fn measured(
        &mut self,
        real: Size,
        frames: u32,
        usage: Usage,
        now: Instant,
    ) -> Option<Speed> {
        // The size was chosen for another display.
        if real != self.real {
            self.meter.latest = None;
            return None;
        }
        let (stretch, gpu_known) = self.meter.stretch(frames, usage, now)?;
        tracing::debug!(?stretch, "play measured");
        self.play.went(stretch);
        self.memory.keep_in_play(&self.play);
        // A machine that says nothing of its GPU may only wait for its processor.
        self.play.speed().filter(|_| gpu_known)
    }

    /// Whether the console does work of its own from now on: that play tells nothing.
    pub fn set_console_busy(&mut self, busy: bool) {
        self.meter.console_busy = busy;
        self.meter.latest = None;
    }

    pub fn paused(&mut self) {
        self.meter.latest = None;
    }

    pub fn resumed(&mut self, now: Instant) {
        self.meter.latest = None;
        self.meter.from = self.meter.from.max(now + RETURN);
    }

    /// The game ends in order, or never started.
    pub fn end(mut self) {
        if self.started {
            self.play.ended();
            self.memory.keep(&self.play);
        }
    }
}

/// Tells how play goes, from one count of the pictures to the next.
struct Meter {
    /// How many times more pixels the next size has, if there is one.
    growth: Option<f64>,
    /// The play before this tells nothing.
    from: Instant,
    console_busy: bool,
    latest: Option<(u32, Usage, Instant)>,
}

impl Meter {
    /// How play went since the last count, if it tells something, and whether the use of the GPU
    /// is known.
    fn stretch(&mut self, frames: u32, usage: Usage, now: Instant) -> Option<(Stretch, bool)> {
        if self.console_busy || now < self.from {
            return None;
        }
        let latest = self.latest.replace((frames, usage.clone(), now));
        let (before, used, then) = latest?;
        let elapsed = now.saturating_duration_since(then);
        // The engine was held up, and not the game alone.
        if elapsed > STRETCH * 2 {
            return None;
        }
        let rate = f64::from(frames.wrapping_sub(before)) / elapsed.as_secs_f64();
        let work = usage.work_since(&used, elapsed)?;
        Some((judge(rate, work, self.growth)?, work != Work::Uncounted))
    }
}

/// How play went with `rate` new pictures a second and that `work` of the GPU. Nothing is said
/// of a game that is late without working the GPU: it loads, limits itself or waits for the
/// processor, and no size helps.
fn judge(rate: f64, work: Work, growth: Option<f64>) -> Option<Stretch> {
    let late = rate < LATE;
    match work {
        Work::Busy(busy) if late => (busy >= BUSY).then_some(Stretch::GpuLate),
        Work::Uncounted if late => (rate >= LOADING).then_some(Stretch::GpuLate),
        Work::None if late => None,
        Work::Busy(busy) if growth.is_some_and(|growth| busy * growth <= ROOM) => {
            Some(Stretch::Spare)
        }
        _ => Some(Stretch::Steady),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HANDHELD: Size = (1280, 800);
    const FULL_HD: Size = (1920, 1080);
    const ULTRA_HD: Size = (3840, 2160);
    /// What the manifest says.
    const PIXEL_POWER: u32 = 225;

    #[test]
    fn the_sizes_offered_are_clearly_below_the_real_one() {
        for (real, offered) in [
            (HANDHELD, vec![800]),
            ((640, 480), vec![480]),
            ((1920, 1200), vec![720, 1200]),
            (FULL_HD, vec![720, 1080]),
            ((2560, 1600), vec![720, 1080, 1600]),
            (ULTRA_HD, vec![720, 1080, 1440, 2160]),
        ] {
            assert_eq!(heights(real), offered, "{real:?}");
        }
    }

    /// The powers read for a UHD Graphics 620, a Steam Deck and a Radeon RX 7600, from their
    /// specifications.
    #[test]
    fn a_first_start_follows_the_power_of_the_gpu() {
        let first = |gpu, real| first(&heights(real), real, PIXEL_POWER, GpuPower(gpu));
        for (gpu, handheld, television) in [
            (None, 800, 720),
            (Some(441), 800, 720),
            (Some(1638), 800, 720),
            (Some(10_874), 800, 1080),
            (Some(u32::MAX), 800, 1080),
        ] {
            assert_eq!(first(gpu, HANDHELD), handheld, "{gpu:?}");
            assert_eq!(first(gpu, ULTRA_HD), television, "{gpu:?}");
        }
        assert_eq!(first(Some(10_874), (1920, 1200)), 1200);
        assert_eq!(first(Some(10_874), FULL_HD), 1080);
    }

    #[test]
    fn a_late_game_is_told_from_one_that_waits_or_limits_itself() {
        let next = Some(2.25);
        for (rate, work, stretch) in [
            (20.0, Work::Busy(0.98), Some(Stretch::GpuLate)),
            // It waits for the processor, or it loads.
            (20.0, Work::Busy(0.4), None),
            (0.1, Work::Busy(0.0), None),
            (20.0, Work::Uncounted, Some(Stretch::GpuLate)),
            (0.1, Work::Uncounted, None),
            // The processor draws.
            (20.0, Work::None, None),
            (60.0, Work::None, Some(Stretch::Steady)),
            (29.9, Work::Busy(0.95), Some(Stretch::Steady)),
            (60.0, Work::Busy(0.9), Some(Stretch::Steady)),
            (60.0, Work::Busy(0.2), Some(Stretch::Spare)),
            (60.0, Work::Uncounted, Some(Stretch::Steady)),
        ] {
            assert_eq!(judge(rate, work, next), stretch, "{rate} {work:?}");
        }
        // Nothing larger to go to.
        assert_eq!(judge(60.0, Work::Busy(0.2), None), Some(Stretch::Steady));
    }

    /// What a driver without counters tells.
    fn uncounted() -> Usage {
        Usage::of("drm-driver:\tnouveau\ndrm-client-id:\t1\n")
    }

    fn meter(now: Instant) -> Meter {
        Meter {
            growth: None,
            from: now + START,
            console_busy: false,
            latest: None,
        }
    }

    #[test]
    fn play_is_judged_between_two_counts_of_the_same_run() {
        let begun = Instant::now();
        let at = |seconds| begun + Duration::from_secs(seconds);
        let mut meter = meter(begun);
        let mut count = |frames, seconds| meter.stretch(frames, uncounted(), at(seconds));
        assert_eq!(count(0, 5), None, "too early");
        assert_eq!(count(100, 15), None, "nothing to compare with");
        assert_eq!(count(1000, 30), Some((Stretch::Steady, false)));
        assert_eq!(count(1300, 45), Some((Stretch::GpuLate, false)));
        assert_eq!(count(1301, 200), None, "the engine was held up");
        meter.console_busy = true;
        assert_eq!(meter.stretch(1600, uncounted(), at(215)), None);
    }

    fn console(cache: &Path) -> Console<'_> {
        Console {
            display: ULTRA_HD,
            gpu: "A GPU".to_owned(),
            gpu_power: GpuPower(Some(10_874)),
            pixel_power: PIXEL_POWER,
            proton: "1-proton".to_owned(),
            cache,
        }
    }

    /// Plays a game for ten minutes at `rate` pictures a second. Returns the height it was offered.
    fn play(cache: &Path, rate: u32) -> u32 {
        let begun = Instant::now();
        let mut display = Display::choose(&console(cache), Path::new("/games/quest/quest.exe"));
        display.started();
        for stretch in 1..=40 {
            let now = begun + STRETCH * stretch;
            display.measured(ULTRA_HD, stretch * 15 * rate, uncounted(), now);
        }
        let height = display.offered().unwrap_or(ULTRA_HD.1);
        display.end();
        height
    }

    #[test]
    fn only_a_start_that_reached_the_game_counts_against_the_size() -> anyhow::Result<()> {
        let cache = tempfile::tempdir()?;
        let choose = || Display::choose(&console(cache.path()), Path::new("/games/quest.exe"));
        choose().end();
        let mut display = choose();
        assert_eq!(display.offered(), Some(1080));
        display.started();
        drop(display);
        assert_eq!(choose().offered(), Some(720));
        Ok(())
    }

    #[test]
    fn play_on_another_display_tells_nothing() -> anyhow::Result<()> {
        let cache = tempfile::tempdir()?;
        let mut display = Display::choose(&console(cache.path()), Path::new("/games/quest.exe"));
        let begun = Instant::now();
        for (real, seconds) in [
            (ULTRA_HD, 15),
            (HANDHELD, 30),
            (ULTRA_HD, 45),
            (ULTRA_HD, 60),
        ] {
            let now = begun + Duration::from_secs(seconds);
            display.measured(real, 0, uncounted(), now);
            assert_eq!(display.meter.latest.is_some(), real == ULTRA_HD);
        }
        Ok(())
    }

    #[test]
    fn the_next_start_follows_what_play_showed() -> anyhow::Result<()> {
        let cache = tempfile::tempdir()?;
        assert_eq!(play(cache.path(), 15), 1080);
        assert_eq!(play(cache.path(), 60), 720);
        // The size that failed is tried again after six good starts.
        for _ in 0..5 {
            assert_eq!(play(cache.path(), 60), 720);
        }
        assert_eq!(play(cache.path(), 60), 1080);
        Ok(())
    }
}
