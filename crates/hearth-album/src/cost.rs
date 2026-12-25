//! What recording may cost, and the size of the pictures that keeps it there.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::unfinished;

/// Time that the processor may take for a picture, on average.
const BUDGET: Duration = Duration::from_millis(4);
/// How long the average is taken over: no scene decides alone.
const WINDOW: Duration = Duration::from_secs(30);
/// One picture in so many may be left out over that time.
const LEFT_OUT: u32 = 10;

const GPU_LINES: [u32; 4] = [1080, 720, 540, 360];
const PROCESSOR_LINES: [u32; 3] = [720, 540, 360];

/// The file of what was found, in the cache.
const FILE: &str = "clips.toml";

/// What encodes the pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoder {
    /// Its time is taken from the game.
    Processor,
    /// Its time costs the game next to nothing, so only pictures left out count.
    Gpu,
}

impl Encoder {
    /// Pictures in a second.
    pub fn rate(self) -> u32 {
        match self {
            Self::Processor => 30,
            Self::Gpu => 60,
        }
    }

    /// The lines that pictures may have, from the most.
    fn lines(self) -> &'static [u32] {
        match self {
            Self::Processor => &PROCESSOR_LINES,
            Self::Gpu => &GPU_LINES,
        }
    }
}

/// The size of the pictures of a clip, both sides even.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoSize {
    pub width: u32,
    pub height: u32,
}

impl VideoSize {
    /// `shown` within so many lines, its shape kept to the nearest even size. It is never
    /// larger. `None` when `shown` has less than two pixels on a side.
    fn within(shown: Self, lines: u32) -> Option<Self> {
        let height = shown.height.min(lines) / 2 * 2;
        if height == 0 {
            return None;
        }
        let width = u64::from(shown.width) * u64::from(height);
        let pairs = (width + u64::from(shown.height)) / (2 * u64::from(shown.height));
        let width = u32::try_from(pairs * 2).ok()?.min(shown.width / 2 * 2);
        (width > 0).then_some(Self { width, height })
    }
}

/// The most lines that this console was found to afford. By default, all are to be tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit(
    /// None when clips are not possible.
    Option<u32>,
);

impl Default for Limit {
    fn default() -> Self {
        Self(Some(u32::MAX))
    }
}

/// The file of a [`Limit`].
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Found {
    encoder: String,
    processor: String,
    /// 0 when clips are not possible.
    lines: u32,
}

impl Limit {
    /// What was found before, from the `cache` directory. Everything is to be tried again
    /// with another `encoder`, which names its version too, or another `processor`, and when
    /// the file is lost or damaged.
    pub fn remembered(cache: &Path, encoder: &str, processor: &str) -> Self {
        let path = cache.join(FILE);
        let found = match fs::read_to_string(&path) {
            Ok(text) => toml::from_str::<Found>(&text).map_err(io::Error::other),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Self::default(),
            Err(error) => Err(error),
        };
        match found {
            Ok(found) if found.encoder == encoder && found.processor == processor => {
                Self((found.lines > 0).then_some(found.lines))
            }
            Ok(_) => Self::default(),
            Err(error) => {
                warn!(path = %path.display(), %error, "cannot tell what clips may cost");
                Self::default()
            }
        }
    }

    /// Remembers it for the next start, in place of what was found before.
    pub fn remember(self, cache: &Path, encoder: &str, processor: &str) -> io::Result<()> {
        let found = Found {
            encoder: encoder.to_owned(),
            processor: processor.to_owned(),
            lines: self.0.unwrap_or(0),
        };
        let text = toml::to_string(&found).map_err(io::Error::other)?;
        fs::create_dir_all(cache)?;
        let mut file = unfinished(cache)?;
        file.write_all(text.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(cache.join(FILE))?;
        Ok(())
    }
}

/// The size of the pictures of a recording, which goes down when they cost too much, and at
/// the end says that clips are not possible. It never goes up: a clip has one size, and what
/// this console cannot afford in one game it would try again in each.
#[derive(Debug, Clone)]
pub struct Cost {
    encoder: Encoder,
    shown: VideoSize,
    limit: Limit,
    /// Since the size changed, or the window started.
    pictures: u32,
    left_out: u32,
    spent: Duration,
}

impl Cost {
    /// For pictures of the size `shown`, within what was found before.
    pub fn new(encoder: Encoder, shown: VideoSize, limit: Limit) -> Self {
        Self {
            encoder,
            shown,
            limit,
            pictures: 0,
            left_out: 0,
            spent: Duration::ZERO,
        }
    }

    /// The size to encode at; none when clips are not possible.
    pub fn size(&self) -> Option<VideoSize> {
        let limit = self.limit.0?;
        let mut lines = self.encoder.lines().iter();
        let &lines = lines.find(|&&lines| lines <= limit)?;
        VideoSize::within(self.shown, lines)
    }

    /// What was found so far, to remember, and for the next recording.
    pub fn limit(&self) -> Limit {
        self.limit
    }

    /// A picture was encoded. `took` is the time that the processor worked on it, without
    /// that when it ran the game instead. Returns whether [`size`](Self::size) changed.
    pub fn encoded(&mut self, took: Duration) -> bool {
        if self.encoder == Encoder::Processor {
            self.spent += took;
        }
        self.count()
    }

    /// A picture was left out, because the one before it was not finished. Returns whether
    /// [`size`](Self::size) changed.
    pub fn left_out(&mut self) -> bool {
        self.left_out += 1;
        self.count()
    }

    fn count(&mut self) -> bool {
        self.pictures += 1;
        let window = WINDOW.as_secs() as u32 * self.encoder.rate();
        // The average of the window is known to be too high as soon as its whole budget is
        // spent: the further from it a console is, the sooner it is relieved.
        let is_too_much = self.spent > BUDGET * window || self.left_out > window / LEFT_OUT;
        if is_too_much {
            self.go_down();
        }
        if is_too_much || self.pictures == window {
            self.pictures = 0;
            self.left_out = 0;
            self.spent = Duration::ZERO;
        }
        is_too_much
    }

    fn go_down(&mut self) {
        // A display with few lines makes the first sizes the same.
        let lines = self.size().map_or(0, |size| size.height);
        let mut fewer = self.encoder.lines().iter().copied();
        self.limit = Limit(fewer.find(|&fewer| fewer < lines));
    }
}

/// The name of the processor, or on ARM the numbers of its kinds of cores, from what the
/// kernel says; empty when it says nothing.
pub fn processor() -> io::Result<String> {
    Ok(processor_of(&fs::read_to_string("/proc/cpuinfo")?))
}

fn processor_of(text: &str) -> String {
    let mut name = BTreeSet::new();
    let mut core = Vec::new();
    for line in text.lines().chain([""]) {
        match line.split_once(':') {
            Some((key, value)) => {
                if ["model name", "CPU implementer", "CPU part"].contains(&key.trim()) {
                    core.push(value.trim());
                }
            }
            // An empty line ends what is said of a core.
            None if core.is_empty() => {}
            None => {
                name.insert(core.join(" "));
                core.clear();
            }
        }
    }
    name.into_iter().collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOWN: VideoSize = VideoSize {
        width: 1920,
        height: 1080,
    };

    fn size(cost: &Cost) -> Option<(u32, u32)> {
        cost.size().map(|size| (size.width, size.height))
    }

    fn at(encoder: Encoder, width: u32, height: u32) -> Cost {
        Cost::new(encoder, VideoSize { width, height }, Limit::default())
    }

    /// Encodes so many seconds of pictures that take `took` each; how many it took to go down.
    fn encode(cost: &mut Cost, seconds: u32, took: Duration) -> Option<u32> {
        (1..=seconds * cost.encoder.rate()).find(|_| cost.encoded(took))
    }

    #[test]
    fn pictures_keep_the_shape_of_the_display() {
        for (encoder, shown, expected) in [
            (Encoder::Processor, (1920, 1080), Some((1280, 720))),
            (Encoder::Processor, (1280, 800), Some((1152, 720))),
            (Encoder::Processor, (3440, 1440), Some((1720, 720))),
            (Encoder::Processor, (1366, 768), Some((1280, 720))),
            (Encoder::Processor, (800, 480), Some((800, 480))),
            (Encoder::Processor, (641, 481), Some((640, 480))),
            (Encoder::Gpu, (3840, 2160), Some((1920, 1080))),
            (Encoder::Gpu, (1280, 800), Some((1280, 800))),
            (Encoder::Gpu, (1, 1080), None),
            (Encoder::Gpu, (0, 0), None),
        ] {
            assert_eq!(size(&at(encoder, shown.0, shown.1)), expected, "{shown:?}");
        }
    }

    #[test]
    fn it_goes_down_to_nothing_and_never_up() {
        let mut cost = Cost::new(Encoder::Processor, SHOWN, Limit::default());
        for expected in [Some((960, 540)), Some((640, 360)), None] {
            assert!(encode(&mut cost, 31, Duration::from_micros(4100)).is_some());
            assert_eq!(size(&cost), expected);
            assert_eq!(encode(&mut cost, 300, Duration::from_millis(4)), None);
        }
    }

    #[test]
    fn a_scene_does_not_decide_but_what_costs_far_too_much_soon_does() {
        let mut cost = Cost::new(Encoder::Processor, SHOWN, Limit::default());
        assert_eq!(encode(&mut cost, 5, Duration::from_millis(12)), None);
        assert_eq!(encode(&mut cost, 25, Duration::from_millis(2)), None);
        let took = encode(&mut cost, 30, Duration::from_millis(40));
        assert_eq!(took, Some(3 * 30 + 1));
    }

    #[test]
    fn pictures_left_out_count_for_any_encoder() {
        for encoder in [Encoder::Processor, Encoder::Gpu] {
            let mut cost = Cost::new(encoder, SHOWN, Limit::default());
            let before = cost.size();
            let lose = |cost: &mut Cost, one_in: u32| {
                (0..120 * encoder.rate()).any(|number| {
                    if number % one_in == 0 {
                        cost.left_out()
                    } else {
                        cost.encoded(Duration::from_millis(3))
                    }
                })
            };
            assert!(!lose(&mut cost, 11));
            assert_eq!(cost.size(), before);
            assert!(lose(&mut cost, 5));
            assert_ne!(cost.size(), before);
        }
        let mut gpu = Cost::new(Encoder::Gpu, SHOWN, Limit::default());
        assert_eq!(encode(&mut gpu, 60, Duration::from_millis(15)), None);
    }

    #[test]
    fn a_small_display_skips_the_sizes_that_change_nothing() {
        let mut cost = at(Encoder::Processor, 800, 480);
        assert!(encode(&mut cost, 30, Duration::from_millis(9)).is_some());
        assert_eq!(size(&cost), Some((600, 360)));
    }

    #[test]
    fn what_was_found_is_remembered_until_an_update() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let cache = dir.path().join("cache");
        let remembered = |encoder, processor| Limit::remembered(&cache, encoder, processor);
        assert_eq!(remembered("x 1", "A"), Limit::default());
        let mut cost = Cost::new(Encoder::Processor, SHOWN, Limit::default());
        for lines in [540, 360, 0] {
            encode(&mut cost, 30, Duration::from_millis(9));
            cost.limit().remember(&cache, "x 1", "A")?;
            let next = Cost::new(Encoder::Processor, SHOWN, remembered("x 1", "A"));
            assert_eq!(size(&next).map_or(0, |(_, height)| height), lines);
        }
        assert_eq!(remembered("x 2", "A"), Limit::default());
        assert_eq!(remembered("x 1", "B"), Limit::default());
        for damaged in ["", "lines = 0", "\u{1}"] {
            fs::write(cache.join(FILE), damaged)?;
            assert_eq!(remembered("x 1", "A"), Limit::default());
        }
        Limit::default().remember(&cache, "x 1", "A")?;
        assert_eq!(remembered("x 1", "A"), Limit::default());
        Ok(())
    }

    #[test]
    fn the_processor_is_named_on_each_architecture() {
        let x86 =
            "processor\t: 0\nmodel name\t: AMD APU\n\nprocessor\t: 1\nmodel name\t: AMD APU\n";
        assert_eq!(processor_of(x86), "AMD APU");
        let core = |part| format!("processor : 0\nCPU implementer\t: 0x41\nCPU part\t: {part}\n\n");
        let arm = [core("0xd05"), core("0xd0a"), core("0xd05")].concat();
        assert_eq!(processor_of(&arm), "0x41 0xd05, 0x41 0xd0a");
        assert_eq!(processor_of(""), "");
    }
}
