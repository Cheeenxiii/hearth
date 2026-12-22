//! Settling the original screen: which screen, and for a television how
//! much of it the GPU can draw (ADR 0024).
#![allow(unsafe_code)]

use std::rc::Rc;
use std::time::Duration;

use super::Original;
use super::Picture;
use super::cache::{Cache, Key};
use super::timing::{self, Capabilities, Timing};
use crate::libretro::PixelFormat;
use crate::video::pass::Image;
use crate::video::rendering::{self, Handheld, Inputs, Kind, Level, State};

/// Frames drawn, and timed, of each level that is measured. A level that
/// the GPU draws in a fraction of a frame is timed to within the noise of a
/// timer query by a few frames; the number is not tuned (unverified on real
/// GPUs).
const MEASURED_FRAMES: u32 = 3;
/// The levels that are measured, cheapest first. The lightest is not: it
/// costs about as much as the plain picture and is where the ladder ends.
const MEASURED_LEVELS: [Level; 2] = [Level::Fast, Level::Reference];

/// What the game host knows when it settles the rendering.
pub struct Probe<'a> {
    /// The core's texture, with the size of the frame it holds.
    pub frame: Image,
    pub picture: Picture,
    pub inputs: &'a Inputs,
    pub frame_period: Duration,
    /// Where the level of a television is kept between runs.
    pub cache: &'a Cache,
}

/// The chain the game keeps until what it was settled on changes.
pub enum Settled {
    Television(Original, Level),
    Lcd(Original),
    /// No chain could be built: the game is drawn like "Soft".
    Unavailable,
}

impl Settled {
    pub fn state(&self) -> State {
        match self {
            Settled::Television(_, level) => State::Television(*level),
            Settled::Lcd(_) => State::Lcd,
            Settled::Unavailable => State::Unavailable,
        }
    }
}

/// Builds the chain of the game's screen. A television is built at the
/// richest level that takes less than a quarter of a frame on the GPU, and,
/// when a level cannot be built, at the next one down: the lightest is the
/// end of the ladder. A GPU that cannot be timed gets the fast level, and
/// one without targets of floats the lightest. The level is remembered, and
/// taken without measuring, until the GPU, its driver, the output, the number
/// of scanlines, the size of the drawn picture or the game host's rendering
/// sources change; a level that cannot be built is forgotten and measured
/// again.
///
/// The vertex array that draws a triangle from `gl_VertexID` must be bound.
pub fn settle(
    gl: &Rc<glow::Context>,
    format: PixelFormat,
    kind: Kind,
    probe: &Probe<'_>,
) -> Settled {
    let settled = match kind {
        Kind::HandheldLcd(handheld) => lcd(gl, format, handheld, probe).map(Settled::Lcd),
        Kind::Television { phase_per_scanline } => {
            television(gl, format, phase_per_scanline, probe)
                .map(|(original, level)| Settled::Television(original, level))
        }
    };
    settled.unwrap_or_else(|error| {
        tracing::error!(cause = format!("{error:#}"), "original screen unavailable");
        Settled::Unavailable
    })
}

/// Builds the chain of the LCD and draws the first frame with it, which
/// makes what the chain needs.
fn lcd(
    gl: &Rc<glow::Context>,
    format: PixelFormat,
    handheld: Handheld,
    probe: &Probe<'_>,
) -> anyhow::Result<Original> {
    let mut original = Original::lcd(gl, format, handheld)?;
    let rendering = rendering::choose(probe.inputs, State::Lcd);
    original.draw(probe.frame, probe.picture, rendering)?;
    Ok(original)
}

/// Builds the chain of a television at `level` and draws the first frame
/// with it: shaders are linked and targets made then, and a level that
/// cannot is found out here.
fn television_at(
    gl: &Rc<glow::Context>,
    format: PixelFormat,
    phase_per_scanline: f32,
    level: Level,
    probe: &Probe<'_>,
) -> anyhow::Result<Original> {
    let mut original = Original::television(gl, format, phase_per_scanline, level)?;
    let rendering = rendering::choose(probe.inputs, State::Television(level));
    original.draw(probe.frame, probe.picture, rendering)?;
    Ok(original)
}

fn television(
    gl: &Rc<glow::Context>,
    format: PixelFormat,
    phase_per_scanline: f32,
    probe: &Probe<'_>,
) -> anyhow::Result<(Original, Level)> {
    let key = Key::new(gl, format, probe.inputs, probe.frame_period);
    if let Some(level) = probe.cache.recall(&key) {
        match television_at(gl, format, phase_per_scanline, level, probe) {
            Ok(original) => {
                tracing::info!(level = level.name(), source = "memory", "television level");
                return Ok((original, level));
            }
            Err(error) => {
                tracing::warn!(?level, "cannot build the remembered level: {error:#}");
                probe.cache.forget(&key);
            }
        }
    }
    let capabilities = Capabilities::of(gl);
    let climbed = ladder(
        capabilities.float_targets,
        |level| television_at(gl, format, phase_per_scanline, level, probe),
        |original, level| judge(gl, original, level, probe, capabilities),
    )?;
    tracing::info!(
        level = climbed.level.name(),
        source = "measurement",
        "television level"
    );
    if climbed.clean {
        probe.cache.remember(&key, climbed.level);
    }
    Ok((climbed.chain, climbed.level))
}

/// What the ladder settled on.
struct Climbed<T> {
    chain: T,
    level: Level,
    /// Whether every level it tried was built and timed, so that the level
    /// is the GPU's and not what a failure left.
    clean: bool,
}

/// Climbs the levels from the cheapest, keeping the richest that fits, and
/// ends at the lightest, which is built when none is kept. A level that
/// cannot be built or measured is skipped with a warning; `floats` tells
/// whether the GPU draws to targets of floats, without which only the
/// lightest is possible.
fn ladder<T>(
    floats: bool,
    mut build: impl FnMut(Level) -> anyhow::Result<T>,
    mut judge: impl FnMut(&mut T, Level) -> anyhow::Result<Verdict>,
) -> anyhow::Result<Climbed<T>> {
    let mut best = None;
    let mut clean = true;
    if floats {
        for level in MEASURED_LEVELS {
            let outcome = build(level).and_then(|mut candidate| {
                let verdict = judge(&mut candidate, level)?;
                Ok((candidate, verdict))
            });
            match outcome {
                Ok((candidate, Verdict::Fits)) => best = Some((candidate, level)),
                Ok((_, Verdict::TooSlow)) => break,
                Ok((candidate, Verdict::Unmeasured(reason))) => {
                    tracing::info!(reason, "cannot time the GPU, so the screen is not measured");
                    clean = false;
                    if level == rendering::UNMEASURED_LEVEL {
                        best = Some((candidate, level));
                    }
                    break;
                }
                Err(error) => {
                    tracing::warn!(?level, "cannot build or time the level: {error:#}");
                    clean = false;
                }
            }
        }
    } else {
        tracing::info!("the GPU has no targets of floats, which the composite signal needs");
    }
    let (chain, level) = match best {
        Some(chain) => chain,
        None => (build(Level::Lightest)?, Level::Lightest),
    };
    Ok(Climbed {
        chain,
        level,
        clean,
    })
}

enum Verdict {
    Fits,
    TooSlow,
    Unmeasured(&'static str),
}

/// Whether `level`, drawn by `original`, takes the GPU less than its share
/// of a frame.
fn judge(
    gl: &glow::Context,
    original: &mut Original,
    level: Level,
    probe: &Probe<'_>,
    capabilities: Capabilities,
) -> anyhow::Result<Verdict> {
    if !capabilities.timer_queries {
        return Ok(Verdict::Unmeasured("the GPU has no timer queries"));
    }
    let rendering = rendering::choose(probe.inputs, State::Television(level));
    let mut total = Duration::ZERO;
    for _ in 0..MEASURED_FRAMES {
        let mut drawn = Ok(());
        // SAFETY: the context is current on this thread and supports timer
        // queries, which was checked above; nothing else queries time.
        let timing = unsafe {
            timing::time(gl, || {
                drawn = original
                    .draw(probe.frame, probe.picture, rendering)
                    .map(drop);
            })
        };
        drawn?;
        match timing {
            Timing::Measured(time) => total += time,
            Timing::Unusable(reason) => return Ok(Verdict::Unmeasured(reason)),
        }
    }
    let fits = rendering::fits(total / MEASURED_FRAMES, probe.frame_period);
    Ok(if fits {
        Verdict::Fits
    } else {
        Verdict::TooSlow
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    type Verdicts = fn() -> anyhow::Result<Verdict>;

    /// A ladder over levels that are built, or not, and judged as given.
    fn climb_clean(
        floats: bool,
        failing: &[Level],
        verdicts: [Verdicts; 2],
    ) -> anyhow::Result<Climbed<()>> {
        let build = |level| {
            if failing.contains(&level) {
                anyhow::bail!("{level:?} fails")
            }
            Ok(())
        };
        let judge = |(): &mut (), level| match level {
            Level::Fast => verdicts[0](),
            _ => verdicts[1](),
        };
        ladder(floats, build, judge)
    }

    fn climb(floats: bool, failing: &[Level], verdicts: [Verdicts; 2]) -> anyhow::Result<Level> {
        climb_clean(floats, failing, verdicts).map(|climbed| climbed.level)
    }

    fn is_clean(floats: bool, failing: &[Level], verdicts: [Verdicts; 2]) -> Option<bool> {
        climb_clean(floats, failing, verdicts)
            .ok()
            .map(|climbed| climbed.clean)
    }

    fn fits() -> anyhow::Result<Verdict> {
        Ok(Verdict::Fits)
    }

    fn too_slow() -> anyhow::Result<Verdict> {
        Ok(Verdict::TooSlow)
    }

    fn unmeasured() -> anyhow::Result<Verdict> {
        Ok(Verdict::Unmeasured("test"))
    }

    fn fails() -> anyhow::Result<Verdict> {
        anyhow::bail!("cannot draw")
    }

    #[test]
    fn the_richest_level_that_fits_is_kept() {
        let cases: [(Verdicts, Verdicts, Level); 6] = [
            (fits, fits, Level::Reference),
            (fits, too_slow, Level::Fast),
            (too_slow, fits, Level::Lightest),
            (too_slow, too_slow, Level::Lightest),
            (fits, unmeasured, Level::Fast),
            (fits, fails, Level::Fast),
        ];
        for (fast, reference, expected) in cases {
            let level = climb(true, &[], [fast, reference]);
            assert_eq!(level.ok(), Some(expected));
        }
    }

    #[test]
    fn a_gpu_that_cannot_be_timed_gets_the_fast_level() {
        assert_eq!(climb(true, &[], [unmeasured, fits]).ok(), Some(Level::Fast));
        assert_eq!(
            climb(true, &[], [fails, unmeasured]).ok(),
            Some(Level::Lightest)
        );
    }

    #[test]
    fn a_level_that_cannot_be_built_gives_way_to_the_one_below() {
        assert_eq!(
            climb(true, &[Level::Reference], [fits, fits]).ok(),
            Some(Level::Fast)
        );
        assert_eq!(
            climb(true, &[Level::Fast, Level::Reference], [fits, fits]).ok(),
            Some(Level::Lightest)
        );
        assert_eq!(
            climb(true, &[Level::Fast], [fits, fits]).ok(),
            Some(Level::Reference)
        );
    }

    #[test]
    fn without_floats_only_the_lightest_is_possible() {
        assert_eq!(climb(false, &[], [fits, fits]).ok(), Some(Level::Lightest));
    }

    #[test]
    fn when_every_level_fails_the_cause_is_the_lightest_s() {
        let error = climb(true, &Level::ALL, [fits, fits]).err();
        assert_eq!(
            error.map(|e| e.to_string()),
            Some("Lightest fails".to_owned())
        );
    }

    #[test]
    fn a_level_is_clean_when_nothing_failed_to_build_or_be_timed() {
        assert_eq!(is_clean(true, &[], [fits, fits]), Some(true));
        assert_eq!(is_clean(true, &[], [fits, too_slow]), Some(true));
        assert_eq!(is_clean(true, &[], [too_slow, fits]), Some(true));
        assert_eq!(is_clean(false, &[], [fits, fits]), Some(true));
    }

    #[test]
    fn a_level_is_not_clean_after_a_failure_to_build_or_time() {
        assert_eq!(
            is_clean(true, &[Level::Reference], [fits, fits]),
            Some(false)
        );
        assert_eq!(is_clean(true, &[Level::Fast], [fits, fits]), Some(false));
        assert_eq!(is_clean(true, &[], [fits, fails]), Some(false));
        assert_eq!(is_clean(true, &[], [fits, unmeasured]), Some(false));
        assert_eq!(is_clean(true, &[], [unmeasured, fits]), Some(false));
    }
}
