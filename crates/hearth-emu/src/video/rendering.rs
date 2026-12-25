//! What "Original screen" draws, decided from the game, the output and the
//! GPU (ADR 0024).

use std::time::Duration;

use super::screen::{Panel, Screen, Subpixel};

/// A mask draws one stripe for each of the three colours, so a triad of fewer
/// than three output pixels cannot show them and makes moiré (reasoning, not
/// measured; unverified on real displays).
const MIN_PIXELS_PER_TRIAD: f32 = 3.0;
/// A stripe narrower than two output pixels, on a screen whose subpixels are
/// not known, beats against them (reasoning; unverified on real displays).
const MIN_STRIPE_WITHOUT_SUBPIXELS: u32 = 2;
/// A grid gap needs a pixel of its own between cells of at least two: three
/// output pixels per game pixel (tuned by eye, as lcd3x is; unverified on
/// real displays).
const MIN_PIXELS_PER_GRID_CELL: f32 = 3.0;
/// The visible lines of a field on a PAL television, the most of any: a
/// picture with more is two interlaced fields.
const MAX_FIELD_LINES: u32 = 288;
/// The frame period of a core that reports no frame rate: 60 Hz.
const FALLBACK_FRAME_PERIOD: Duration = Duration::from_micros(16_667);
/// The part of a frame period that the rendering may take on the GPU: what
/// is left goes to the game, the audio and the compositor (chosen, not
/// measured; unverified on real GPUs).
const BUDGET_DIVISOR: u32 = 4;
/// The level taken when the GPU cannot be timed: it draws the composite
/// signal and a tube of the cost of a fast one.
pub const UNMEASURED_LEVEL: Level = Level::Fast;

/// The handhelds whose LCD is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handheld {
    GameBoyColor,
    GameBoyAdvance,
    GameGear,
    /// The first model's, for both screens.
    NintendoDs,
}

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
    /// A handheld's LCD.
    HandheldLcd(Handheld),
}

impl Kind {
    /// The screen of a system, if it has a row in ADR 0024.
    pub fn of_system(system: &str) -> Option<Kind> {
        match system {
            // 341 dots of 2/3 of a cycle: 227 1/3 cycles a line.
            "nes" | "snes" => Some(Kind::Television {
                phase_per_scanline: 1.0 / 3.0,
            }),
            // 228 cycles a line: 3420 master clocks of 1/15 of a cycle on the Mega
            // Drive, 342 dots of 2/3 of one on the Master System.
            "md" | "sms" => Some(Kind::Television {
                phase_per_scanline: 0.0,
            }),
            // 3413 video clocks of 1/15 of a cycle: 227 8/15 cycles a line.
            "ps1" => Some(Kind::Television {
                phase_per_scanline: 8.0 / 15.0,
            }),
            // A Game Boy Color plays the games of both.
            "gb" | "gbc" => Some(Kind::HandheldLcd(Handheld::GameBoyColor)),
            "gba" => Some(Kind::HandheldLcd(Handheld::GameBoyAdvance)),
            "gg" => Some(Kind::HandheldLcd(Handheld::GameGear)),
            "nds" => Some(Kind::HandheldLcd(Handheld::NintendoDs)),
            _ => None,
        }
    }
}

/// The scanlines a television draws for a picture of `rows` rows. A console
/// that interlaces draws half of the rows in each field, and both fields in
/// the same place but for half a line, so the tube shows the lines of one.
/// Mesen-S also doubles the lines of the modes that only double the width.
pub fn scanlines(rows: u32) -> u32 {
    if rows > MAX_FIELD_LINES {
        rows / 2
    } else {
        rows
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
    /// The name the logs give the level.
    pub fn name(self) -> &'static str {
        match self {
            Level::Reference => "reference",
            Level::Fast => "fast",
            Level::Lightest => "lightest",
        }
    }

    /// The level that [`Level::name`] gives `name` to.
    pub fn named(name: &str) -> Option<Level> {
        match name {
            "reference" => Some(Level::Reference),
            "fast" => Some(Level::Fast),
            "lightest" => Some(Level::Lightest),
            _ => None,
        }
    }
}

#[cfg(test)]
impl Level {
    pub const ALL: [Level; 3] = [Level::Reference, Level::Fast, Level::Lightest];
}

/// What a game's screen came to be, once settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Television(Level),
    Lcd,
    /// The screen could not be built: the game is drawn like "Soft".
    Unavailable,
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
    /// Draws like "Soft": the system has no screen to show, or the screen
    /// could not be built.
    Soft,
    Television(Television),
    Lcd(Lcd),
}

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
        Game {
            kind,
            frame_period: frame_period(fps),
        }
    }
}

/// The time a frame lasts at `fps`, or at 60 Hz when that is no usable rate.
pub fn frame_period(fps: f64) -> Duration {
    if fps.is_finite() && fps > 0.0 {
        Duration::from_secs_f64(1.0 / fps)
    } else {
        FALLBACK_FRAME_PERIOD
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inputs {
    pub kind: Option<Kind>,
    /// The lines the screen draws.
    pub lines: u32,
    /// The pixels of a line, on a screen that shows them. The signal of a
    /// television has none, whatever the game draws.
    pub columns: Option<u32>,
    /// The picture as drawn on the output, in pixels.
    pub picture: (u32, u32),
    pub screen: Screen,
}

impl Inputs {
    /// The inputs of a game whose picture has `frame` pixels.
    pub fn new(
        kind: Option<Kind>,
        frame: (u32, u32),
        picture: (u32, u32),
        screen: Screen,
    ) -> Inputs {
        let (columns, lines) = match kind {
            Some(Kind::Television { .. }) => (None, scanlines(frame.1)),
            Some(Kind::HandheldLcd(_)) | None => (Some(frame.0), frame.1),
        };
        Inputs {
            kind,
            lines,
            columns,
            picture,
            screen,
        }
    }
}

/// What to draw for a picture, with the screen settled as `state`.
pub fn choose(inputs: &Inputs, state: State) -> Rendering {
    let ratio = |picture: u32, frame: u32| picture as f32 / frame.max(1) as f32;
    let per_line = ratio(inputs.picture.1, inputs.lines);
    match (inputs.kind, state) {
        (Some(Kind::Television { .. }), State::Television(level)) => {
            Rendering::Television(Television {
                level,
                mask: mask(per_line, inputs.screen.subpixel),
                scanlines: match inputs.screen.panel {
                    Panel::BuiltIn => Scanlines::Soft,
                    Panel::External => Scanlines::Crisp,
                },
            })
        }
        (Some(Kind::HandheldLcd(_)), State::Lcd) => Rendering::Lcd(Lcd {
            grid: inputs
                .columns
                .map(|columns| per_line.min(ratio(inputs.picture.0, columns)))
                .is_some_and(|per_pixel| per_pixel >= MIN_PIXELS_PER_GRID_CELL),
        }),
        _ => Rendering::Soft,
    }
}

/// Whether a level that takes the GPU `time` to draw a frame is cheap
/// enough for a game that runs at `frame_period`.
pub fn fits(time: Duration, frame_period: Duration) -> bool {
    time < frame_period / BUDGET_DIVISOR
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
        _ => Mask::Stripes(stripe.max(MIN_STRIPE_WITHOUT_SUBPIXELS)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERIOD: Duration = Duration::from_micros(16_667);
    const TELEVISION: Kind = Kind::Television {
        phase_per_scanline: 0.0,
    };
    const LCD: Kind = Kind::HandheldLcd(Handheld::GameBoyAdvance);

    fn inputs(kind: Kind, frame: (u32, u32), picture: (u32, u32)) -> Inputs {
        Inputs::new(Some(kind), frame, picture, Screen::UNKNOWN)
    }

    fn at_fast(inputs: &Inputs) -> Rendering {
        choose(inputs, State::Television(Level::Fast))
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
        assert_eq!(Kind::of_system("psp"), None);
        let mut soft = inputs(TELEVISION, (256, 240), (1067, 800));
        soft.kind = Kind::of_system("3ds");
        assert_eq!(at_fast(&soft), Rendering::Soft);
    }

    #[test]
    fn systems_have_the_screen_of_their_row() {
        for system in ["nes", "snes", "md", "sms", "ps1"] {
            assert!(matches!(
                Kind::of_system(system),
                Some(Kind::Television { .. })
            ));
        }
        for (system, handheld) in [
            ("gb", Handheld::GameBoyColor),
            ("gbc", Handheld::GameBoyColor),
            ("gba", Handheld::GameBoyAdvance),
            ("gg", Handheld::GameGear),
            ("nds", Handheld::NintendoDs),
        ] {
            assert_eq!(Kind::of_system(system), Some(Kind::HandheldLcd(handheld)));
        }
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
    fn a_level_is_found_by_its_name() {
        for level in Level::ALL {
            assert_eq!(Level::named(level.name()), Some(level));
        }
        assert_eq!(Level::named("full"), None);
    }

    #[test]
    fn the_level_is_the_one_the_screen_is_settled_at() {
        for level in Level::ALL {
            let case = inputs(TELEVISION, (256, 240), (1067, 800));
            let rendering = choose(&case, State::Television(level));
            assert_eq!(television(rendering).level, level);
        }
    }

    #[test]
    fn a_screen_that_could_not_be_built_draws_soft() {
        let case = inputs(TELEVISION, (256, 240), (1067, 800));
        assert_eq!(choose(&case, State::Unavailable), Rendering::Soft);
        let lcd = inputs(LCD, (240, 160), (1200, 800));
        assert_eq!(choose(&lcd, State::Unavailable), Rendering::Soft);
    }

    /// The heights of the consoles' pictures, with and without overscan, and
    /// of their two fields together.
    #[test]
    fn an_interlaced_picture_has_the_scanlines_of_one_field() {
        for lines in [192, 224, 239, 240, 256, 288] {
            assert_eq!(scanlines(lines), lines);
        }
        for lines in [224, 239, 240, 256, 288] {
            assert_eq!(scanlines(2 * lines), lines);
        }
        let of = |kind, rows| inputs(kind, (320, rows), (1306, 1000));
        assert_eq!(of(TELEVISION, 448), of(TELEVISION, 224));
        assert_ne!(of(LCD, 448), of(LCD, 224));
    }

    /// Mega Drive games switch between 320 and 256 pixels a line in play.
    #[test]
    fn a_television_does_not_depend_on_the_width_of_the_game_s_picture() {
        let of = |kind, width| inputs(kind, (width, 224), (1306, 1000));
        assert_eq!(of(TELEVISION, 320), of(TELEVISION, 256));
        assert_ne!(of(LCD, 320), of(LCD, 256));
    }

    #[test]
    fn a_state_of_another_screen_draws_soft() {
        let television = inputs(TELEVISION, (256, 240), (1067, 800));
        assert_eq!(choose(&television, State::Lcd), Rendering::Soft);
        let lcd = inputs(LCD, (240, 160), (1200, 800));
        assert_eq!(
            choose(&lcd, State::Television(Level::Fast)),
            Rendering::Soft
        );
    }

    #[test]
    fn a_level_fits_when_it_takes_less_than_a_quarter_of_a_frame() {
        let budget = PERIOD / 4;
        assert!(fits(Duration::ZERO, PERIOD));
        assert!(fits(budget - Duration::from_nanos(1), PERIOD));
        assert!(!fits(budget, PERIOD));
        assert!(!fits(PERIOD, PERIOD));
        // The budget follows the game's own frame period.
        let slow = Duration::from_millis(20);
        assert!(fits(Duration::from_millis(4), slow));
        assert!(!fits(Duration::from_millis(5), slow));
    }

    #[test]
    fn the_lcd_grid_needs_three_output_pixels_per_game_pixel() {
        let grid = |picture| match choose(&inputs(LCD, (240, 160), picture), State::Lcd) {
            Rendering::Lcd(lcd) => lcd.grid,
            other => panic!("not an LCD: {other:?}"),
        };
        assert!(!grid((479, 319)));
        assert!(!grid((720, 479)));
        assert!(grid((720, 480)));
        assert!(grid((1200, 800)));
    }
}
