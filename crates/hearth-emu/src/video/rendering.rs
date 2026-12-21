//! What "Original screen" draws, decided once from the game, the output and
//! the GPU (ADR 0024).

use std::time::Duration;

use super::screen::{Panel, Screen, Subpixel};

/// A phosphor mask needs at least this many output pixels per triad, or it
/// makes moiré.
const MIN_PIXELS_PER_TRIAD: f32 = 3.0;
/// An LCD grid needs at least this many output pixels per game pixel.
const MIN_PIXELS_PER_GRID_CELL: f32 = 3.0;
/// The frame period of a core that reports no frame rate.
const FALLBACK_FRAME_PERIOD: Duration = Duration::from_micros(16_667);
/// The part of a frame period that the rendering may take on the GPU.
const BUDGET_DIVISOR: u32 = 4;

/// The screen a system was made for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A cathode-ray television fed by composite video.
    Television {
        /// Colorburst cycles that a scanline gains over the one before: the
        /// part of a cycle by which a line is longer than a whole number of
        /// them.
        phase_per_scanline: f32,
    },
    /// A handheld's unlit LCD.
    HandheldLcd,
}

impl Kind {
    /// The screen of a system, if it has a row in ADR 0024.
    pub fn of_system(system: &str) -> Option<Kind> {
        match system {
            // 341 dots of 2/3 of a cycle: 227 1/3 cycles a line.
            "nes" | "snes" => Some(Kind::Television {
                phase_per_scanline: 1.0 / 3.0,
            }),
            // 3420 master clocks of 1/15 of a cycle: 228 cycles a line.
            "md" => Some(Kind::Television {
                phase_per_scanline: 0.0,
            }),
            "gba" => Some(Kind::HandheldLcd),
            _ => None,
        }
    }
}

/// How much of the television the GPU draws, richest first.
///
/// ADR 0024 also names Full and HD, which draw crt-guest-advanced where
/// Fast draws its fast variant; they are not ported yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Composite video, then cathode-retro's own tube.
    Reference,
    /// Composite video, then the fast variant of crt-guest-advanced.
    Fast,
    /// One pass, about as cheap as the plain picture, without composite
    /// video.
    Lightest,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Reference, Level::Fast, Level::Lightest];
}

/// The phosphor mask of a television.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mask {
    None,
    /// One stripe per subpixel, in this order.
    Subpixels(Subpixel),
    /// Stripes of this many output pixels, whatever the subpixels.
    Stripes(u32),
}

/// How dark the gaps between scanlines are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scanlines {
    Crisp,
    Soft,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Television {
    pub level: Level,
    pub mask: Mask,
    pub scanlines: Scanlines,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lcd {
    /// Whether the gaps between pixels are drawn.
    pub grid: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rendering {
    /// Draws like "Soft": the system has no screen to show, or the GPU
    /// cannot draw it.
    Soft,
    Television(Television),
    Lcd(Lcd),
}

/// What the GPU took to draw one frame of a level.
pub type Measured<'a> = &'a [(Level, Duration)];

/// What the game host knows of the game before its first frame.
#[derive(Clone, Copy, Debug)]
pub struct Game {
    pub kind: Option<Kind>,
    /// The time one frame of the game lasts.
    pub frame_period: Duration,
}

impl Game {
    /// A core that reports no usable frame rate is taken for a 60 Hz one.
    pub fn new(kind: Option<Kind>, fps: f64) -> Game {
        let frame_period = if fps.is_finite() && fps > 0.0 {
            Duration::from_secs_f64(1.0 / fps)
        } else {
            FALLBACK_FRAME_PERIOD
        };
        Game { kind, frame_period }
    }
}

pub struct Inputs {
    pub kind: Option<Kind>,
    /// The game's picture, in pixels.
    pub frame: (u32, u32),
    /// The picture as drawn on the output, in pixels.
    pub picture: (u32, u32),
    pub screen: Screen,
}

/// What to draw for a picture, with the television at `level`.
pub fn choose(inputs: &Inputs, level: Level) -> Rendering {
    let Some(kind) = inputs.kind else {
        return Rendering::Soft;
    };
    let ratio = |picture: u32, frame: u32| picture as f32 / frame.max(1) as f32;
    let per_line = ratio(inputs.picture.1, inputs.frame.1);
    let per_pixel = per_line.min(ratio(inputs.picture.0, inputs.frame.0));
    match kind {
        Kind::Television { .. } => Rendering::Television(Television {
            level,
            mask: mask(per_line, inputs.screen.subpixel),
            scanlines: match inputs.screen.panel {
                Panel::BuiltIn => Scanlines::Soft,
                Panel::External => Scanlines::Crisp,
            },
        }),
        Kind::HandheldLcd => Rendering::Lcd(Lcd {
            grid: per_pixel >= MIN_PIXELS_PER_GRID_CELL,
        }),
    }
}

/// The richest level that takes less than a quarter of a frame; the fast
/// one when nothing was measured; the lightest when none is cheap enough.
pub fn level(measured: Option<Measured<'_>>, frame_period: Duration) -> Level {
    let Some(measured) = measured else {
        return Level::Fast;
    };
    let budget = frame_period / BUDGET_DIVISOR;
    Level::ALL
        .into_iter()
        .find(|level| {
            measured
                .iter()
                .any(|&(measured, time)| measured == *level && time < budget)
        })
        .unwrap_or(Level::Lightest)
}

/// A triad is as wide as a game line is tall, in whole stripes of three.
/// Stripes of one output pixel are the subpixels, when the output has them
/// in a known horizontal order; otherwise a stripe is at least two pixels.
fn mask(pixels_per_line: f32, subpixel: Subpixel) -> Mask {
    if pixels_per_line < MIN_PIXELS_PER_TRIAD {
        return Mask::None;
    }
    let stripe = (pixels_per_line / 3.0).round() as u32;
    match (stripe, subpixel) {
        (1, Subpixel::HorizontalRgb | Subpixel::HorizontalBgr) => Mask::Subpixels(subpixel),
        _ => Mask::Stripes(stripe.max(2)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERIOD: Duration = Duration::from_micros(16_667);
    const TELEVISION: Kind = Kind::Television {
        phase_per_scanline: 0.0,
    };

    fn inputs(kind: Kind, frame: (u32, u32), picture: (u32, u32)) -> Inputs {
        Inputs {
            kind: Some(kind),
            frame,
            picture,
            screen: Screen::UNKNOWN,
        }
    }

    fn at_fast(inputs: &Inputs) -> Rendering {
        choose(inputs, Level::Fast)
    }

    fn television(rendering: Rendering) -> Television {
        match rendering {
            Rendering::Television(television) => television,
            other => panic!("not a television: {other:?}"),
        }
    }

    #[test]
    fn a_core_without_a_frame_rate_has_a_sixty_hertz_period() {
        for fps in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(Game::new(None, fps).frame_period, FALLBACK_FRAME_PERIOD);
        }
        assert_eq!(
            Game::new(None, 50.0).frame_period,
            Duration::from_millis(20)
        );
    }

    #[test]
    fn systems_without_a_row_draw_soft() {
        assert_eq!(Kind::of_system("ps1"), None);
        let mut soft = inputs(TELEVISION, (256, 240), (1067, 800));
        soft.kind = Kind::of_system("3ds");
        assert_eq!(at_fast(&soft), Rendering::Soft);
    }

    #[test]
    fn systems_have_the_screen_of_their_row() {
        for system in ["nes", "snes", "md"] {
            assert!(matches!(
                Kind::of_system(system),
                Some(Kind::Television { .. })
            ));
        }
        assert_eq!(Kind::of_system("gba"), Some(Kind::HandheldLcd));
    }

    #[test]
    fn the_mask_needs_three_output_pixels_per_line() {
        let below = television(at_fast(&inputs(TELEVISION, (256, 240), (1920, 719))));
        let at = television(at_fast(&inputs(TELEVISION, (256, 240), (1920, 720))));
        assert_eq!(below.mask, Mask::None);
        assert_eq!(at.mask, Mask::Stripes(2));
    }

    #[test]
    fn known_horizontal_subpixels_align_the_mask_to_them() {
        for subpixel in [Subpixel::HorizontalRgb, Subpixel::HorizontalBgr] {
            let mut aligned = inputs(TELEVISION, (256, 240), (1067, 800));
            aligned.screen.subpixel = subpixel;
            assert_eq!(
                television(at_fast(&aligned)).mask,
                Mask::Subpixels(subpixel)
            );
        }
    }

    #[test]
    fn stripes_are_never_thinner_than_two_pixels_without_known_subpixels() {
        for (lines, expected) in [(3.0, 2), (4.4, 2), (5.0, 2), (7.4, 2), (7.6, 3), (12.0, 4)] {
            let picture = (1000, (240.0 * lines) as u32);
            let rendering = television(at_fast(&inputs(TELEVISION, (256, 240), picture)));
            assert_eq!(rendering.mask, Mask::Stripes(expected), "{lines} lines");
        }
    }

    #[test]
    fn a_subpixel_stripe_gives_way_to_wider_ones_when_lines_are_tall() {
        let mut tall = inputs(TELEVISION, (256, 240), (1067, 240 * 6));
        tall.screen.subpixel = Subpixel::HorizontalRgb;
        assert_eq!(television(at_fast(&tall)).mask, Mask::Stripes(2));
    }

    #[test]
    fn built_in_panels_get_soft_scanlines() {
        let mut panel = inputs(TELEVISION, (256, 240), (1067, 800));
        assert_eq!(television(at_fast(&panel)).scanlines, Scanlines::Crisp);
        panel.screen.panel = Panel::BuiltIn;
        assert_eq!(television(at_fast(&panel)).scanlines, Scanlines::Soft);
    }

    #[test]
    fn without_timer_queries_the_fast_level_is_taken() {
        assert_eq!(level(None, PERIOD), Level::Fast);
    }

    #[test]
    fn the_level_is_the_one_the_decision_is_made_at() {
        for level in Level::ALL {
            let case = inputs(TELEVISION, (256, 240), (1067, 800));
            assert_eq!(television(choose(&case, level)).level, level);
        }
    }

    #[test]
    fn the_richest_level_under_a_quarter_of_a_frame_is_taken() {
        let budget = PERIOD / 4;
        let ms = Duration::from_millis;
        let cases: [(&[(Level, Duration)], Level); 5] = [
            (
                &[(Level::Reference, ms(1)), (Level::Fast, ms(1))],
                Level::Reference,
            ),
            (
                &[(Level::Reference, budget), (Level::Fast, budget - ms(1))],
                Level::Fast,
            ),
            (
                &[(Level::Reference, ms(9)), (Level::Fast, ms(2))],
                Level::Fast,
            ),
            (
                &[(Level::Reference, ms(9)), (Level::Fast, ms(9))],
                Level::Lightest,
            ),
            (&[], Level::Lightest),
        ];
        for (measured, expected) in cases {
            assert_eq!(level(Some(measured), PERIOD), expected, "{measured:?}");
        }
    }

    #[test]
    fn the_lcd_grid_needs_three_output_pixels_per_game_pixel() {
        let grid = |picture| match at_fast(&inputs(Kind::HandheldLcd, (240, 160), picture)) {
            Rendering::Lcd(lcd) => lcd.grid,
            other => panic!("not an LCD: {other:?}"),
        };
        assert!(!grid((479, 319)));
        assert!(!grid((720, 479)));
        assert!(grid((720, 480)));
        assert!(grid((1200, 800)));
    }
}
