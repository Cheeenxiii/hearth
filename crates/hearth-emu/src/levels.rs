//! The size at which a core draws a 3D game
//! ([ADR 0048](../../../docs/adr/0048-what-a-machine-can-run.md)): the levels that the engine
//! manifest lists, each a whole number of times the console's own size, the one a game starts
//! with, and what its play tells of the next start.

mod memory;
mod meter;
mod record;

use std::str::FromStr;
use std::time::{Duration, Instant};

use hearth_engine::PictureSettings;
use hearth_engine::control::Speed;

use crate::libretro::OptionOverride;
use crate::video::layout::{self, Rect};

pub use self::memory::{Machine, Memory, core_build};
use self::meter::{Meter, Seen};
use self::record::Play;

/// How many times the console's pixels a level draws, in both directions.
pub type Scale = u32;

/// The scale of a game that is drawn at its console's own size, whatever the machine.
pub const CONSOLE_SIZE: Scale = 1;

/// How many times the power that a level needs the GPU must have. The needs in the manifests
/// are estimates, and the same raw power is not the same speed from one GPU to the next.
const MARGIN: u64 = 4;

/// The raw power of the GPU, in billions of operations a second, if its driver tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuPower(pub Option<u32>);

impl FromStr for GpuPower {
    type Err = String;

    fn from_str(argument: &str) -> Result<GpuPower, String> {
        match argument {
            "unknown" => Ok(GpuPower(None)),
            number => number
                .parse()
                .map(|power| GpuPower(Some(power)))
                .map_err(|_| "expected a whole number or unknown".to_owned()),
        }
    }
}

/// The width and height of a screen of the console, in its own pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl FromStr for Size {
    type Err = String;

    fn from_str(argument: &str) -> Result<Size, String> {
        let length = |text: &str| text.parse().ok().filter(|&length| length > 0);
        argument
            .split_once('x')
            .and_then(|(width, height)| {
                Some(Size {
                    width: length(width)?,
                    height: length(height)?,
                })
            })
            .ok_or_else(|| "expected <width>x<height>".to_owned())
    }
}

/// `--level <scale>:<key>=<value>`: the option that makes the core draw `scale` times the
/// console's pixels in both directions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Level {
    pub scale: Scale,
    pub option: OptionOverride,
}

impl FromStr for Level {
    type Err = String;

    fn from_str(argument: &str) -> Result<Level, String> {
        let (scale, option) = argument
            .split_once(':')
            .and_then(|(scale, option)| Some((scale.parse().ok().filter(|&s| s > 0)?, option)))
            .ok_or("expected <scale>:<key>=<value>")?;
        Ok(Level {
            scale,
            option: option.parse()?,
        })
    }
}

/// A screen of the console and the window that shows it.
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    pub screen: Size,
    /// Width and height of the window; zero when the compositor leaves them to the game.
    pub window: (u32, u32),
}

impl Shown {
    /// The picture as it is drawn in the window.
    pub fn picture(self, settings: PictureSettings) -> Rect {
        let aspect = self.screen.width as f32 / self.screen.height as f32;
        layout::picture(self.window, aspect, settings.fill_screen)
    }

    /// The smallest whole number of times the console's size that covers the drawn picture.
    fn covering(self, settings: PictureSettings) -> Scale {
        let Size { width, height } = self.screen;
        let picture = self.picture(settings);
        picture
            .width
            .div_ceil(width)
            .max(picture.height.div_ceil(height))
            .max(1)
    }
}

/// The levels whose picture shows, from the lightest: none is richer than the smallest that
/// covers the picture on every screen.
pub fn that_show<'a>(
    mut levels: Vec<&'a Level>,
    shown: &[Shown],
    settings: PictureSettings,
) -> Vec<&'a Level> {
    let covering = shown.iter().map(|shown| shown.covering(settings)).max();
    levels.sort_unstable_by_key(|level| level.scale);
    let enough = levels
        .iter()
        .position(|level| covering.is_none_or(|covering| level.scale >= covering));
    levels.truncate(enough.map_or(levels.len(), |enough| enough + 1));
    levels
}

/// Those of `levels` whose picture the GPU can draw, no side longer than `largest`. A core
/// draws the `screens` of its console in one picture, one above the other.
pub fn that_fit<'a>(levels: &'a [Level], screens: &[Size], largest: u32) -> Vec<&'a Level> {
    let width = screens.iter().map(|screen| screen.width).max();
    let height = screens.iter().map(|screen| screen.height).sum();
    let side = width.unwrap_or(0).max(height);
    let fits = |level: &&Level| level.scale.checked_mul(side).is_some_and(|s| s <= largest);
    levels.iter().filter(fits).collect()
}

/// The scale at which a game starts when nothing was measured of it: the richest of `levels`,
/// from the lightest, whose need leaves the GPU a wide margin. Without the GPU's power, the
/// lightest. `pixel_power` is what a pixel takes, in thousands of operations a second.
pub fn reported(
    levels: &[&Level],
    pixel_power: u32,
    gpu: GpuPower,
    shown: &[Shown],
) -> Option<Scale> {
    let console: u64 = shown
        .iter()
        .map(|shown| u64::from(shown.screen.width) * u64::from(shown.screen.height))
        .sum();
    let fits = |level: &&&Level| {
        let pixels = console * u64::from(level.scale).pow(2);
        let need = pixels * u64::from(pixel_power) * MARGIN;
        gpu.0
            .is_some_and(|power| need <= u64::from(power) * 1_000_000)
    };
    let richest = levels.iter().rfind(fits).or(levels.first())?;
    Some(richest.scale)
}

/// The level that a game starts with.
pub struct Start<'a> {
    memory: Memory,
    play: Play,
    /// From the lightest.
    levels: Vec<&'a Level>,
}

impl<'a> Start<'a> {
    /// Starts the game of `memory` at one of `levels`, from the lightest, which is `reported`
    /// when nothing is remembered. Without a level, the game is only measured.
    pub fn new(mut memory: Memory, levels: Vec<&'a Level>, reported: Scale) -> Start<'a> {
        let scales: Vec<Scale> = levels.iter().map(|level| level.scale).collect();
        Start {
            play: memory.start(&scales, reported),
            memory,
            levels,
        }
    }

    /// Whether the console keeps up with the game, by the last times that it was played.
    pub fn speed(&self) -> Option<Speed> {
        self.play.speed()
    }

    pub fn level(&self) -> Option<&'a Level> {
        let scale = self.play.scale();
        self.levels
            .iter()
            .copied()
            .find(|level| level.scale == scale)
    }

    /// Follows the game, which shows each frame for `period`. It is remembered as started at
    /// its level, if it has one, from here on: nothing else can fail between this and its first
    /// frame.
    pub fn follow(mut self, period: Duration) -> Adjustment {
        if self.levels.is_empty() {
            self.memory.keep_in_play(&self.play);
        } else {
            self.memory.keep(&self.play);
        }
        let scale = self.play.scale();
        let next = self
            .levels
            .iter()
            .map(|level| level.scale)
            .find(|&s| s > scale);
        Adjustment {
            meter: Meter::new(period, scale, next),
            lighter: self
                .levels
                .into_iter()
                .filter(|level| level.scale < scale)
                .cloned()
                .collect(),
            memory: self.memory,
            play: self.play,
        }
    }
}

/// What play showed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Measured {
    /// One more stretch of it.
    Stretch,
    /// The game is so late that its picture has to become lighter in sight of the player, with
    /// this option.
    Lower(OptionOverride),
}

/// Measures the game as it is played, for the level of its next start. It goes on at a lighter
/// one when that is needed.
pub struct Adjustment {
    memory: Memory,
    play: Play,
    meter: Meter,
    /// The levels below the one the game is drawn at, from the lightest.
    lighter: Vec<Level>,
}

impl Adjustment {
    pub fn set_period(&mut self, period: Duration) {
        self.meter.set_period(period);
    }

    /// The GPU took `time` for a frame.
    pub fn drew(&mut self, time: Duration) {
        self.meter.drew(time);
    }

    /// The game ran `played` frames at `now` to show the last of them. In time, it shows
    /// `rate` of them a second. Returns what that showed, once enough was played.
    pub fn frames(&mut self, played: u64, rate: f64, now: Instant) -> Option<Measured> {
        match self.meter.frames(played, rate, now)? {
            Seen::Stretch(stretch) => {
                tracing::debug!(?stretch, "play measured");
                if self.play.went(stretch) {
                    self.memory.keep_in_play(&self.play);
                }
                Some(Measured::Stretch)
            }
            Seen::BadlyLate => self.go_down().map(Measured::Lower),
        }
    }

    pub fn console_busy(&self) -> bool {
        self.meter.console_busy()
    }

    /// Whether the console does work of its own from now on: that play tells nothing.
    pub fn set_console_busy(&mut self, busy: bool) {
        self.meter.set_console_busy(busy);
    }

    /// The same as [`Start::speed`], with this time included.
    pub fn speed(&self) -> Option<Speed> {
        self.play.speed()
    }

    /// The game comes back from a pause, which hides a change: returns the option to change
    /// if its next start would be at a lighter level.
    pub fn resumed(&mut self) -> Option<OptionOverride> {
        self.meter.resumed();
        self.play.is_late().then(|| self.go_down()).flatten()
    }

    fn go_down(&mut self) -> Option<OptionOverride> {
        let level = self.lighter.pop()?;
        self.meter.changed(level.scale, self.play.scale());
        self.play.go_down(level.scale, self.lighter.is_empty());
        self.memory.keep_in_play(&self.play);
        tracing::info!(scale = level.scale, "level lowered in play");
        Some(level.option)
    }

    /// The game pauses. What was measured is kept, without holding the pause back.
    pub fn paused(&mut self) {
        self.memory.keep_in_play(&self.play);
    }

    /// Keeps what was measured so far for the next start.
    pub fn keep(&mut self) {
        self.memory.keep(&self.play);
    }

    /// The game ends in order.
    pub fn end(mut self) {
        self.play.ended();
        self.keep();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the manifests of the PSP and the Nintendo 3DS say.
    const PSP: Size = Size {
        width: 480,
        height: 272,
    };
    const PSP_PIXEL: u32 = 130;
    const N3DS: [Size; 2] = [
        Size {
            width: 400,
            height: 240,
        },
        Size {
            width: 320,
            height: 240,
        },
    ];
    const N3DS_PIXEL: u32 = 260;

    const HANDHELD: (u32, u32) = (1280, 800);
    const FULL_HD: (u32, u32) = (1920, 1080);
    const ULTRA_HD: (u32, u32) = (3840, 2160);

    const FIT: PictureSettings = PictureSettings {
        picture: hearth_engine::Picture::Sharp,
        surround: hearth_engine::Surround::Black,
        fill_screen: false,
    };

    fn levels(scales: impl IntoIterator<Item = u32>) -> Result<Vec<Level>, String> {
        scales
            .into_iter()
            .map(|scale| format!("{scale}:size={scale}").parse())
            .collect()
    }

    /// The scale a game starts at when nothing is remembered.
    fn first(levels: &[Level], pixel: u32, gpu: Option<u32>, shown: &[Shown]) -> Option<Scale> {
        reported(
            &that_show(levels.iter().collect(), shown, FIT),
            pixel,
            GpuPower(gpu),
            shown,
        )
    }

    fn psp(gpu: Option<u32>, window: (u32, u32)) -> Result<Option<u32>, String> {
        let levels = levels(1..=8)?;
        let shown = [Shown {
            screen: PSP,
            window,
        }];
        Ok(first(&levels, PSP_PIXEL, gpu, &shown))
    }

    /// The powers read for a UHD Graphics 620, a Steam Deck and a Radeon RX 7600, from their
    /// specifications, and one below them all.
    #[test]
    fn a_stronger_gpu_starts_a_game_at_a_richer_level() -> Result<(), String> {
        for (gpu, handheld, television) in [(50, 1, 1), (441, 2, 2), (1638, 3, 4), (10_874, 3, 8)] {
            assert_eq!(psp(Some(gpu), HANDHELD)?, Some(handheld), "{gpu}");
            assert_eq!(psp(Some(gpu), ULTRA_HD)?, Some(television), "{gpu}");
        }
        Ok(())
    }

    #[test]
    fn without_the_gpu_s_power_a_game_starts_at_its_console_s_size() -> Result<(), String> {
        for window in [HANDHELD, FULL_HD, ULTRA_HD] {
            assert_eq!(psp(None, window)?, Some(1));
        }
        Ok(())
    }

    #[test]
    fn no_level_is_richer_than_the_picture_shows() -> Result<(), String> {
        let strongest = Some(u32::MAX);
        for (window, scale) in [
            ((480, 272), 1),
            ((481, 273), 2),
            (HANDHELD, 3),
            (FULL_HD, 4),
            (ULTRA_HD, 8),
            ((7680, 4320), 8),
            ((0, 0), 1),
        ] {
            assert_eq!(psp(strongest, window)?, Some(scale), "{window:?}");
        }
        // The smallest that covers it, where the levels skip some sizes.
        let levels = levels([1, 2, 4, 8])?;
        let shown = [Shown {
            screen: PSP,
            window: HANDHELD,
        }];
        assert_eq!(first(&levels, PSP_PIXEL, strongest, &shown), Some(4));
        Ok(())
    }

    #[test]
    fn a_stretched_picture_is_covered_in_both_directions() -> Result<(), String> {
        let shown = Shown {
            screen: N3DS[1],
            window: (1920, 720),
        };
        assert_eq!(shown.covering(FIT), 3);
        let fill_screen = PictureSettings {
            fill_screen: true,
            ..FIT
        };
        assert_eq!(shown.covering(fill_screen), 6);
        Ok(())
    }

    #[test]
    fn two_screens_cost_both_and_the_larger_picture_decides() -> Result<(), String> {
        let levels = levels(1..=10)?;
        let on = |gpu, windows: [(u32, u32); 2]| {
            let shown = [0, 1].map(|index| Shown {
                screen: N3DS[index],
                window: windows[index],
            });
            first(&levels, N3DS_PIXEL, Some(gpu), &shown)
        };
        assert_eq!(on(u32::MAX, [(640, 800), (640, 800)]), Some(2));
        assert_eq!(on(u32::MAX, [FULL_HD, HANDHELD]), Some(5));
        // 172800 pixels at four times the need of 260 thousand each take 180 billion.
        assert_eq!(on(4 * 180, [FULL_HD, HANDHELD]), Some(2));
        assert_eq!(on(4 * 179, [FULL_HD, HANDHELD]), Some(1));
        Ok(())
    }

    #[test]
    fn a_level_whose_picture_the_gpu_cannot_draw_is_left_out() -> Result<(), String> {
        let levels = levels(1..=10)?;
        assert_eq!(that_fit(&levels, &N3DS, 16_384).len(), 10);
        // Two screens of 240 lines.
        assert_eq!(that_fit(&levels, &N3DS, 4096).len(), 8);
        assert_eq!(that_fit(&levels, &[PSP], 4096).len(), 8);
        Ok(())
    }

    /// Starts a game at the richest of three levels, on a GPU whose picture takes `drawn`
    /// milliseconds, and gives the options changed over 40 seconds of play, where it shows
    /// `shown` pictures a second, with a pause at `pause`.
    fn changed(
        cache: &std::path::Path,
        (shown, drawn): (u32, u64),
        pause: Option<u32>,
    ) -> Result<Vec<OptionOverride>, String> {
        let levels = levels(1..=3)?;
        let mut adjustment = started(cache, &levels, 3).follow(Duration::from_micros(16_667));
        let start = Instant::now();
        let mut options = Vec::new();
        for frame in 0..40 * shown {
            if pause == Some(frame) {
                options.extend(adjustment.resumed());
            }
            adjustment.drew(Duration::from_millis(drawn));
            let now = start + Duration::from_secs(1) * frame / shown;
            if let Some(Measured::Lower(option)) = adjustment.frames(1, 60.0, now) {
                options.push(option);
            }
        }
        Ok(options)
    }

    fn started<'a>(cache: &std::path::Path, levels: &'a [Level], reported: Scale) -> Start<'a> {
        let machine = Machine {
            system: "psp".to_owned(),
            gpu: "a GPU".to_owned(),
            core: "a build".to_owned(),
            pictures: vec![FULL_HD],
        };
        let memory = Memory::open(Some(cache), machine, "/games/a.iso".to_owned());
        Start::new(memory, levels.iter().collect(), reported)
    }

    /// It falls to the lightest, a level at a time, and stays there.
    #[test]
    fn a_game_far_behind_goes_down_to_the_lightest_level() -> Result<(), String> {
        let cache = tempfile::tempdir().map_err(|error| error.to_string())?;
        let options = changed(cache.path(), (20, 50), None)?;
        assert_eq!(options, ["size=2".parse()?, "size=1".parse()?]);
        // Known at once, although the game did not end in order.
        let levels = levels(1..=3)?;
        let next = started(cache.path(), &levels, 3);
        assert_eq!(next.level().map(|level| level.scale), Some(1));
        Ok(())
    }

    /// Five minutes of it, on a GPU that takes 2 milliseconds for a frame.
    #[test]
    fn a_game_with_time_to_spare_starts_a_level_higher() -> Result<(), String> {
        let cache = tempfile::tempdir().map_err(|error| error.to_string())?;
        let levels = levels(1..=3)?;
        let level = || {
            started(cache.path(), &levels, 1)
                .level()
                .map(|level| level.scale)
        };
        assert_eq!(level(), Some(1));
        let mut adjustment =
            started(cache.path(), &levels, 1).follow(Duration::from_micros(16_667));
        let start = Instant::now();
        for frame in 0..60 * 315 {
            adjustment.drew(Duration::from_millis(2));
            let now = start + Duration::from_secs(1) * frame / 60;
            let lowered = adjustment.frames(1, 60.0, now);
            assert!(!matches!(lowered, Some(Measured::Lower(_))));
        }
        adjustment.end();
        assert_eq!(level(), Some(2));
        Ok(())
    }

    /// A damaged file ends the game before it is followed.
    #[test]
    fn a_game_that_never_ran_is_not_remembered() -> Result<(), String> {
        let cache = tempfile::tempdir().map_err(|error| error.to_string())?;
        let levels = levels(1..=3)?;
        for _ in 0..3 {
            let start = started(cache.path(), &levels, 3);
            assert_eq!(start.level().map(|level| level.scale), Some(3));
        }
        Ok(())
    }

    #[test]
    fn a_game_in_time_keeps_its_level_when_it_comes_back() -> Result<(), String> {
        let cache = tempfile::tempdir().map_err(|error| error.to_string())?;
        assert_eq!(changed(cache.path(), (60, 10), Some(1500))?, []);
        Ok(())
    }

    #[test]
    fn a_game_that_would_start_lower_goes_down_as_it_comes_back() -> Result<(), String> {
        let cache = tempfile::tempdir().map_err(|error| error.to_string())?;
        let levels = levels(1..=3)?;
        let mut adjustment =
            started(cache.path(), &levels, 3).follow(Duration::from_micros(16_667));
        // Not far enough behind to go down at once.
        let start = Instant::now();
        for frame in 0..45 * 150 {
            adjustment.drew(Duration::from_millis(20));
            let now = start + Duration::from_secs(1) * frame / 45;
            let lowered = adjustment.frames(1, 60.0, now);
            assert!(!matches!(lowered, Some(Measured::Lower(_))));
        }
        assert_eq!(adjustment.resumed(), Some("size=2".parse()?));
        assert_eq!(adjustment.resumed(), None);
        Ok(())
    }

    /// The engine of a system without levels: nothing is chosen, and the play is judged.
    #[test]
    fn a_game_without_levels_is_measured_too() -> Result<(), String> {
        let cache = tempfile::tempdir().map_err(|error| error.to_string())?;
        for before in 0..4 {
            let start = started(cache.path(), &[], CONSOLE_SIZE);
            assert_eq!(start.level(), None);
            let slow = (before >= 3).then_some(Speed::Slow);
            assert_eq!(start.speed(), slow, "after {before} starts");
            let mut adjustment = start.follow(Duration::from_micros(16_667));
            let start = Instant::now();
            for frame in 0..40 * 150 {
                let now = start + Duration::from_secs(1) * frame / 40;
                adjustment.frames(1, 60.0, now);
            }
            adjustment.end();
        }
        Ok(())
    }

    #[test]
    fn arguments_are_read_as_the_manifest_writes_them() {
        assert_eq!("1638".parse(), Ok(GpuPower(Some(1638))));
        assert_eq!("unknown".parse(), Ok(GpuPower(None)));
        assert!("-1".parse::<GpuPower>().is_err());
        assert_eq!("480x272".parse(), Ok(PSP));
        for size in ["480", "0x272", "480x", "480x272x1"] {
            assert!(size.parse::<Size>().is_err(), "{size}");
        }
        let level = "2:a=b:c".parse::<Level>();
        assert_eq!(
            level,
            "a=b:c".parse().map(|option| Level { scale: 2, option })
        );
        for level in ["a=b", "0:a=b", "x:a=b", "2:a"] {
            assert!(level.parse::<Level>().is_err(), "{level}");
        }
    }
}
