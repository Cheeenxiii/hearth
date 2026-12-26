//! What the pictures of the VM's outputs must show.
//!
//! The measures are shares of the picture, not exact images: fonts, antialiasing and the
//! clock vary between runs, and the test game's band changes colour at every frame.

use std::fs::{self, File};
use std::io::{BufReader, Write};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use hearth_test_ps1::two_discs;
use png::{BitDepth, ColorType};

use crate::cover;

use super::output::{Output, PanelOrientation, expected_primary, lit_by_shell};
use super::scenario::{
    CONSOLES, FIRST_DISC_PICTURE, GAME_PICTURE, HOME_IMPORTED_PICTURE, PANEL_ALONE_PICTURE,
    SECOND_DISC_PICTURE, Scenario,
};

/// Percentage of the pixels from which one colour makes a picture flat. The commonest
/// colour takes some 70% of home without games, and 92% of the test game.
const FLAT_SHARE: usize = 99;

/// Percentage of the pixels in which two screens differ at least. Two pictures of the test
/// game differ by its band, a tenth of the picture; quick access changes over a third.
const SCREEN_CHANGE_SHARE: usize = 20;

/// Percentage of a sampled region that must be as expected, so that a notice over the game
/// is accepted.
const REGION_SHARE: usize = 90;

const WHOLE: [usize; 2] = [0, 100];

/// Smallest share of a picture, in percent, that each half of a cover on a tile of home takes.
/// It takes over 3% of any output up to 16:9.
const COVER_HALF_SHARE: usize = 3;

/// The columns of a picture, in percent, that a 4:3 game fills on any screen up to 16:9.
const MIDDLE: [usize; 2] = [13, 87];

/// Smallest share, in percent, of the row of buttons of the two-screen test game that one held
/// button takes. Its square takes 6%.
const HELD_BUTTON_SHARE: usize = 3;

/// Smallest difference of a channel that counts: a step of the 15-bit colours of the test
/// game.
const COLOUR_STEP: u8 = 8;

const BLACK: Colour = [0; 3];
const WHITE: Colour = [0xff; 3];

/// Ground of the lower screen of the two-screen test game.
const LOWER_SCREEN_GROUND: Colour = [0, 0, 0x42];

/// The compositor's background, `bgBase` of the design system.
const BG_BASE: Colour = [0x10, 0x11, 0x13];

/// Largest difference of a channel that a cross-fade over the background leaves on it.
const BLEND_ERROR: u8 = 2;

/// Colour in which QEMU writes, on black, that an output is off. The message is one line.
const PLACEHOLDER_TEXT: Colour = [0xaa; 3];
const PLACEHOLDER_TEXT_SHARE: usize = 1;

/// Share of the width and of the height, in percent and around the centre, that holds the
/// logo of the boot scene. Its name takes up to half of the width of a 4:3 output, and its H
/// alone a quarter of the height.
const BOOT_LOGO_AREA: usize = 50;

/// Smallest share of a screen, in percent, that its background takes. It takes two thirds of
/// home.
const SCREEN_GROUND_SHARE: usize = 25;

/// The sentence that tells that no session can run, in percent of the picture: the least it
/// takes of the width, how far from the middle it can be, and the height that holds it. Its
/// size is that of the smallest display: with a TV on a handheld, it takes half of the width
/// of the handheld and a third of that of the TV.
const SENTENCE_WIDTH: usize = 30;
const SENTENCE_OFFSET: usize = 2;
const SENTENCE_HEIGHT: usize = 6;

type Colour = [u8; 3];

/// What a picture of a start or of a power-off shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shown {
    /// The output is off, or black.
    Nothing,
    /// The compositor's background alone.
    Background,
    /// The background and the logo, or what its flame lights of it, in the middle.
    BootScene,
    /// Anything drawn on the background, which still takes a good share.
    Screen,
    /// A screen darkened behind a dialog.
    Dimmed,
    /// Anything else, such as text on black.
    Other,
}

/// What an output must show.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Content {
    /// Nothing: the output is off.
    Off,
    /// The compositor's background alone.
    Background,
    /// Anything drawn on it.
    Screen,
    /// The same, with the test cover on a tile of home.
    Cover,
    /// The test game, upright. The upper screen of the two-screen one is like it.
    Game,
    /// The Windows test game, which is white and as wide as a 16:9 output.
    WindowsGame,
    /// One line of text in the middle of the background.
    Sentence,
    /// The lower screen of the two-screen test game, upright.
    LowerScreen {
        /// The game must show that a button is held, which one that has stopped does not.
        held: bool,
    },
    /// Both screens of the two-screen test game side by side, upright, with a button held.
    BothScreens,
    /// A test game that fills its picture with this colour: that of two discs, which takes it
    /// from the one in the drive, or one of several consoles, which tells whether it found its
    /// save.
    Filled(Colour),
    /// The PSP test game, once it has found its save.
    PspGame,
}

impl Content {
    /// What `output`, one of `outputs`, must show at the end of `scenario`, or in the
    /// picture `name` taken during it.
    pub fn expected(
        scenario: Scenario,
        outputs: &[Output],
        output: &Output,
        name: Option<&str>,
    ) -> Self {
        if scenario == Scenario::Games {
            // The shell is masked, and the compositor by itself lights every output.
            Self::Background
        } else if scenario == Scenario::NoSession {
            Self::Sentence
        } else if scenario == Scenario::TwoScreens {
            match (output.built_in, name == Some(PANEL_ALONE_PICTURE)) {
                (false, false) => Self::Game,
                (false, true) => Self::Off,
                (true, false) => Self::LowerScreen {
                    held: name.is_some(),
                },
                (true, true) => Self::BothScreens,
            }
        } else if !lit_by_shell(outputs, output) {
            Self::Off
        } else if scenario == Scenario::TwoDiscs && name == Some(FIRST_DISC_PICTURE) {
            Self::Filled(two_discs::COLOURS[0])
        } else if scenario == Scenario::TwoDiscs
            && name.is_none_or(|name| name == SECOND_DISC_PICTURE)
        {
            Self::Filled(two_discs::COLOURS[1])
        } else if scenario == Scenario::SeveralConsoles
            && let Some(colour) = console_colour(name)
        {
            Self::Filled(colour)
        } else if scenario.plays()
            && name.is_none_or(|name| name == GAME_PICTURE)
            && expected_primary(outputs) == Some(output)
        {
            match scenario {
                Scenario::WindowsGame => Self::WindowsGame,
                Scenario::MachineFit => Self::PspGame,
                _ => Self::Game,
            }
        } else if scenario == Scenario::Import && name == Some(HOME_IMPORTED_PICTURE) {
            Self::Cover
        } else {
            Self::Screen
        }
    }
}

/// What the game of several consoles shows in the picture `name`, or at the end of the scenario.
fn console_colour(name: Option<&str>) -> Option<Colour> {
    let [.., last] = &CONSOLES;
    let name = name.unwrap_or(last.again_picture);
    CONSOLES.iter().find_map(|console| {
        let [first, again] = console.colours;
        if name == console.first_picture {
            Some(first)
        } else if name == console.again_picture {
            Some(again)
        } else {
            None
        }
    })
}

/// A picture of an output, as its panel is mounted.
#[derive(Debug)]
pub struct Picture {
    width: usize,
    height: usize,
    orientation: PanelOrientation,
    pixels: Vec<Colour>,
}

impl Picture {
    /// Reads QEMU's screen dump of `output`, which must have the size of its mode.
    pub fn read(path: &Path, output: &Output) -> Result<Self> {
        let file = File::open(path)?;
        let mut reader = png::Decoder::new(BufReader::new(file)).read_info()?;
        let mut data = vec![0; reader.output_buffer_size().context("it is too large")?];
        let info = reader.next_frame(&mut data)?;
        ensure!(
            info.color_type == ColorType::Rgb && info.bit_depth == BitDepth::Eight,
            "it is {:?} {:?}, expected 8-bit RGB",
            info.color_type,
            info.bit_depth
        );
        let mode = output.mode;
        ensure!(
            (info.width, info.height) == (mode.width, mode.height),
            "it is {}x{}, expected {mode}",
            info.width,
            info.height
        );
        data.truncate(info.buffer_size());
        Ok(Self {
            width: info.width as usize,
            height: info.height as usize,
            orientation: output.panel_orientation.unwrap_or(PanelOrientation::Normal),
            pixels: data.as_chunks().0.to_vec(),
        })
    }

    /// Reads QEMU's screen dump of `output` in its default format, which costs QEMU less than
    /// a PNG file. It has the size that the firmware or the kernel has set.
    pub fn read_ppm(path: &Path, output: &Output) -> Result<Self> {
        let data = fs::read(path)?;
        let mut parts = data
            .strip_prefix(b"P6\n")
            .context("it is not a PPM file")?
            .splitn(3, |byte| byte.is_ascii_whitespace());
        let mut number = |what| -> Result<usize> {
            let part = parts.next().with_context(|| format!("it has no {what}"))?;
            Ok(std::str::from_utf8(part)?.parse()?)
        };
        let (width, height) = (number("width")?, number("height")?);
        let pixels = parts
            .next()
            .and_then(|rest| rest.strip_prefix(b"255\n"))
            .context("it does not have 8 bits per channel")?;
        let (pixels, rest) = pixels.as_chunks();
        ensure!(
            rest.is_empty() && !pixels.is_empty() && pixels.len() == width * height,
            "it is not {width}x{height}"
        );
        Ok(Self {
            width,
            height,
            orientation: output.panel_orientation.unwrap_or(PanelOrientation::Normal),
            pixels: pixels.to_vec(),
        })
    }

    /// Writes the picture as a PNG file, as QEMU dumped it.
    pub fn write_png(&self, file: impl Write) -> Result<()> {
        let (width, height) = (u32::try_from(self.width)?, u32::try_from(self.height)?);
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(ColorType::Rgb);
        encoder.set_depth(BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(self.pixels.as_flattened())?;
        writer.finish()?;
        Ok(())
    }

    /// Whether `other` cannot be told from the picture.
    pub fn looks_like(&self, other: &Self) -> bool {
        (self.width, self.height) == (other.width, other.height)
            && self
                .pixels
                .iter()
                .zip(&other.pixels)
                .all(|(&a, &b)| !differ(a, b))
    }

    pub fn shown(&self) -> Shown {
        if self.is_placeholder() {
            return Shown::Nothing;
        }
        let ground = self.pixels[0];
        let is_background = is_near(ground, BG_BASE);
        let is_central =
            |at: usize, size: usize| (2 * at).abs_diff(size) * 100 <= size * BOOT_LOGO_AREA;
        let mut drawn = 0;
        let mut only_central = true;
        for (index, &pixel) in self.pixels.iter().enumerate() {
            if differ(pixel, ground) {
                drawn += 1;
                only_central &= is_central(index % self.width, self.width)
                    && is_central(index / self.width, self.height);
            }
        }
        let ground_share = (self.pixels.len() - drawn) * 100 / self.pixels.len();
        if drawn == 0 && !differ(ground, BLACK) {
            Shown::Nothing
        } else if ground_share < SCREEN_GROUND_SHARE {
            Shown::Other
        } else if !is_background {
            if is_dimmed_background(ground) {
                Shown::Dimmed
            } else {
                Shown::Other
            }
        } else if drawn == 0 {
            Shown::Background
        } else if only_central {
            Shown::BootScene
        } else {
            Shown::Screen
        }
    }

    /// Fails unless the picture shows `content`.
    pub fn check(&self, content: Content) -> Result<()> {
        let off = self.is_placeholder();
        let (shown, problem) = match content {
            Content::Off => (off, "the output is on, expected it off"),
            _ if off => (false, "the output is off"),
            Content::Background => (
                self.flat_colour().is_some_and(|flat| differ(flat, BLACK)),
                "it is not the compositor's background alone",
            ),
            Content::Screen => (self.flat_colour().is_none(), "it is a single colour"),
            Content::Cover => (
                self.shows_cover(),
                "it does not show the cover of the test game",
            ),
            Content::WindowsGame => (
                self.flat_colour().is_some_and(|flat| !differ(flat, WHITE)),
                "it does not show the Windows test game alone",
            ),
            Content::Game => (self.shows_game(), "it does not show the test game upright"),
            Content::Sentence => (
                self.shows_sentence(),
                "it does not show one line of text on the background",
            ),
            Content::LowerScreen { held } => (
                self.shows_lower_screen() && (!held || self.shows_held_button([9, 91], [46, 54])),
                "it does not show the lower screen of the test game upright, as it must be played",
            ),
            Content::BothScreens => (
                self.shows_both_screens(),
                "it does not show both screens of the test game side by side, with a button held",
            ),
            Content::Filled(colour) => (
                self.mostly(MIDDLE, [2, 98], |pixel| !differ(pixel, colour)),
                "it does not show the test game in the right colour",
            ),
            Content::PspGame => (
                self.mostly(MIDDLE, [2, 48], |pixel| {
                    !differ(pixel, hearth_test_psp::AGAIN)
                }),
                "it does not show the PSP test game with its save",
            ),
        };
        ensure!(shown, problem);
        Ok(())
    }

    /// Whether `other`, a picture of the same output, shows another screen.
    pub fn shows_other_screen(&self, other: &Self) -> bool {
        let pairs = self.pixels.iter().zip(&other.pixels);
        let changed = pairs.filter(|(a, b)| differ(**a, **b)).count();
        changed * 100 >= self.pixels.len() * SCREEN_CHANGE_SHARE
    }

    fn shows_cover(&self) -> bool {
        let share = |colour| self.share(WHOLE, WHOLE, |pixel| !differ(pixel, colour));
        cover::HALVES
            .into_iter()
            .all(|half| share(half) >= COVER_HALF_SHARE)
    }

    fn shows_sentence(&self) -> bool {
        let (width, height) = self.upright_size();
        let drawn: Vec<(usize, usize)> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .filter(|&(x, y)| differ(self.upright(x, y), BG_BASE))
            .collect();
        let columns = drawn.iter().map(|&(x, _)| x);
        let (Some(left), Some(right)) = (columns.clone().min(), columns.max()) else {
            return false;
        };
        (right - left) * 100 >= width * SENTENCE_WIDTH
            && left.abs_diff(width - 1 - right) * 100 <= width * SENTENCE_OFFSET
            && drawn
                .iter()
                .all(|&(_, y)| (2 * y).abs_diff(height) * 100 <= height * SENTENCE_HEIGHT)
    }

    /// Whether QEMU drew the picture itself because the guest shows nothing.
    fn is_placeholder(&self) -> bool {
        let text = self.count(PLACEHOLDER_TEXT);
        text > 0
            && text * 100 < self.pixels.len() * PLACEHOLDER_TEXT_SHARE
            && text + self.count(BLACK) == self.pixels.len()
    }

    /// The colour of a flat picture.
    fn flat_colour(&self) -> Option<Colour> {
        // Majority vote: a colour that takes over half of the pixels is the one left.
        let mut colour = BLACK;
        let mut votes = 0_usize;
        for &pixel in &self.pixels {
            if votes == 0 {
                colour = pixel;
            }
            if pixel == colour {
                votes += 1;
            } else {
                votes -= 1;
            }
        }
        (self.count(colour) * 100 >= self.pixels.len() * FLAT_SHARE).then_some(colour)
    }

    fn count(&self, colour: Colour) -> usize {
        self.pixels.iter().filter(|&&pixel| pixel == colour).count()
    }

    /// Whether the picture shows the test game (`tests/roms/hearth-test`) upright: a
    /// coloured band over the top tenth and black below, down to the squares of the held
    /// buttons in the bottom fifth, which the upper screen of `tests/roms/two-screens` does not
    /// have. Both games fill the height of a 16:9 screen.
    fn shows_game(&self) -> bool {
        self.mostly(MIDDLE, [2, 8], |pixel| differ(pixel, BLACK))
            && self.mostly(MIDDLE, [12, 80], |pixel| !differ(pixel, BLACK))
    }

    /// Whether the picture shows the lower screen of the test game (`tests/roms/two-screens`)
    /// upright: its ground from the top down to the squares of the buttons, halfway.
    fn shows_lower_screen(&self) -> bool {
        self.mostly(MIDDLE, [2, 44], is_lower_screen_ground)
    }

    /// Whether the picture shows the two screens of the test game (`tests/roms/two-screens`)
    /// upright, each across half the width of a 16:10 panel and between a fifth and four
    /// fifths of its height.
    fn shows_both_screens(&self) -> bool {
        let (left, right) = ([5, 45], [55, 95]);
        self.mostly(left, [21, 24], |pixel| differ(pixel, BLACK))
            && self.mostly(left, [26, 78], |pixel| !differ(pixel, BLACK))
            && self.mostly(right, [21, 46], is_lower_screen_ground)
            && self.shows_held_button([50, 100], [48, 52])
    }

    /// Whether the row of buttons of `tests/roms/two-screens`, between two sides and two
    /// heights in percent, shows one held.
    fn shows_held_button(&self, columns: [usize; 2], rows: [usize; 2]) -> bool {
        let is_white = |pixel| !differ(pixel, WHITE);
        self.share(columns, rows, is_white) >= HELD_BUTTON_SHARE
    }

    /// Whether `expected` holds in most of the picture between two sides and two heights,
    /// in percent from the left and from the top once upright.
    fn mostly(
        &self,
        columns: [usize; 2],
        rows: [usize; 2],
        expected: impl Fn(Colour) -> bool,
    ) -> bool {
        self.share(columns, rows, expected) >= REGION_SHARE
    }

    /// The share of the pixels there, in percent, in which `expected` holds.
    fn share(
        &self,
        columns: [usize; 2],
        rows: [usize; 2],
        expected: impl Fn(Colour) -> bool,
    ) -> usize {
        let (width, height) = self.upright_size();
        let [top, bottom] = rows.map(|percent| height * percent / 100);
        let [left, right] = columns.map(|percent| width * percent / 100);
        let columns = left..right;
        let matching = (top..bottom)
            .flat_map(|y| columns.clone().map(move |x| (x, y)))
            .filter(|&(x, y)| expected(self.upright(x, y)))
            .count();
        matching * 100 / ((bottom - top) * columns.len())
    }

    fn upright_size(&self) -> (usize, usize) {
        if self.orientation.is_sideways() {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }

    /// The pixel that the player sees at `(x, y)`.
    fn upright(&self, x: usize, y: usize) -> Colour {
        let (right, bottom) = (self.width - 1, self.height - 1);
        let (x, y) = self.orientation.on_panel((x, y), (right, bottom));
        self.pixels[y * self.width + x]
    }
}

fn is_lower_screen_ground(pixel: Colour) -> bool {
    !differ(pixel, LOWER_SCREEN_GROUND)
}

/// Whether `a` is `b`, but for what a cross-fade leaves.
fn is_near(a: Colour, b: Colour) -> bool {
    a.iter().zip(b).all(|(&a, b)| a.abs_diff(b) <= BLEND_ERROR)
}

/// Whether `ground` is the background under a black veil, whatever its opacity.
fn is_dimmed_background(ground: Colour) -> bool {
    let [_, _, light] = ground;
    let [_, _, full] = BG_BASE;
    let veiled = BG_BASE.map(|channel| {
        let dimmed = u16::from(channel) * u16::from(light) / u16::from(full);
        u8::try_from(dimmed).unwrap_or(u8::MAX)
    });
    (1..full).contains(&light) && is_near(ground, veiled)
}

fn differ(a: Colour, b: Colour) -> bool {
    a.iter().zip(b).any(|(&a, b)| a.abs_diff(b) >= COLOUR_STEP)
}

#[cfg(test)]
mod tests {
    use hearth_test_sega_8_bit::System;

    use super::*;
    use crate::vm::output::parse;

    const HOME: Colour = [0x10, 0x11, 0x13];
    const PANEL: Colour = [0x18, 0x19, 0x1c];
    const BAND: Colour = [0xde, 0x18, 0x00];

    /// A 160x100 screen with `areas`, each `[left, top, right, bottom]`, drawn on `ground`
    /// and dumped from a panel mounted as `orientation`.
    fn picture(
        orientation: PanelOrientation,
        ground: Colour,
        areas: &[([usize; 4], Colour)],
    ) -> Picture {
        let (width, height) = if orientation.is_sideways() {
            (100, 160)
        } else {
            (160, 100)
        };
        let mut pixels = vec![ground; width * height];
        for &([left, top, right, bottom], colour) in areas {
            for (x, y) in (top..bottom).flat_map(|y| (left..right).map(move |x| (x, y))) {
                let (px, py) = match orientation {
                    PanelOrientation::Normal => (x, y),
                    PanelOrientation::UpsideDown => (159 - x, 99 - y),
                    PanelOrientation::LeftSideUp => (y, 159 - x),
                    PanelOrientation::RightSideUp => (99 - y, x),
                };
                pixels[py * width + px] = colour;
            }
        }
        Picture {
            width,
            height,
            orientation,
            pixels,
        }
    }

    fn upright(ground: Colour, areas: &[([usize; 4], Colour)]) -> Picture {
        picture(PanelOrientation::Normal, ground, areas)
    }

    fn game(band: Colour) -> Picture {
        upright(BLACK, &[([5, 0, 155, 10], band)])
    }

    fn lower_screen(button: Colour) -> Picture {
        upright(
            BLACK,
            &[
                ([13, 0, 147, 100], LOWER_SCREEN_GROUND),
                ([19, 45, 27, 54], button),
            ],
        )
    }

    fn both_screens(button: Colour) -> Picture {
        upright(
            BLACK,
            &[
                ([0, 20, 80, 25], BAND),
                ([80, 20, 160, 80], LOWER_SCREEN_GROUND),
                ([84, 47, 89, 53], button),
            ],
        )
    }

    fn home() -> Picture {
        upright(HOME, &[([6, 36, 160, 70], PANEL)])
    }

    fn quick_access() -> Picture {
        upright(
            BLACK,
            &[([5, 0, 155, 10], [0x1e, 0x0d, 0]), ([0, 0, 59, 100], PANEL)],
        )
    }

    fn placeholder() -> Picture {
        upright(BLACK, &[([70, 50, 90, 51], PLACEHOLDER_TEXT)])
    }

    /// The contents that `picture` is accepted as.
    fn accepted(picture: &Picture) -> Vec<Content> {
        [
            Content::Off,
            Content::Background,
            Content::Screen,
            Content::Cover,
            Content::Game,
            Content::WindowsGame,
            Content::Sentence,
            Content::LowerScreen { held: false },
            Content::LowerScreen { held: true },
            Content::BothScreens,
        ]
        .into_iter()
        .filter(|&content| picture.check(content).is_ok())
        .collect()
    }

    #[test]
    fn tells_what_a_picture_shows() {
        assert_eq!(accepted(&placeholder()), [Content::Off]);
        assert_eq!(accepted(&upright(BLACK, &[])), []);
        assert_eq!(
            accepted(&upright([0x10, 0x11, 0x13], &[])),
            [Content::Background]
        );
        assert_eq!(
            accepted(&upright(WHITE, &[])),
            [Content::Background, Content::WindowsGame]
        );
        assert_eq!(accepted(&home()), [Content::Screen]);
        let [left, right] = cover::HALVES;
        let covered = |bottom| {
            let tile = [([20, 30, 38, bottom], left), ([38, 30, 56, bottom], right)];
            upright(HOME, &tile)
        };
        assert_eq!(accepted(&covered(65)), [Content::Screen, Content::Cover]);
        assert_eq!(accepted(&covered(50)), [Content::Screen]);
        assert_eq!(accepted(&quick_access()), [Content::Screen]);
        assert_eq!(accepted(&game(BAND)), [Content::Screen, Content::Game]);
        assert_eq!(
            accepted(&upright(HOME, &[([40, 48, 120, 52], [0xff; 3])])),
            [Content::Screen, Content::Sentence]
        );
        assert_eq!(
            accepted(&upright(HOME, &[([20, 48, 100, 52], [0xff; 3])])),
            [Content::Screen]
        );
        // The band can take the colour of QEMU's text.
        assert_eq!(
            accepted(&game(PLACEHOLDER_TEXT)),
            [Content::Screen, Content::Game]
        );
        assert_eq!(
            accepted(&lower_screen(LOWER_SCREEN_GROUND)),
            [Content::Screen, Content::LowerScreen { held: false }]
        );
        assert_eq!(
            accepted(&lower_screen(WHITE)),
            [
                Content::Screen,
                Content::LowerScreen { held: false },
                Content::LowerScreen { held: true }
            ]
        );
        assert_eq!(
            accepted(&both_screens(LOWER_SCREEN_GROUND)),
            [Content::Screen]
        );
        assert_eq!(
            accepted(&both_screens(WHITE)),
            [Content::Screen, Content::BothScreens]
        );
    }

    #[test]
    fn tells_the_boot_scene_from_other_pictures() {
        let logo = [45, 40, 115, 60];
        for (picture, shown) in [
            (upright(BLACK, &[]), Shown::Nothing),
            (placeholder(), Shown::Nothing),
            (upright(HOME, &[]), Shown::Background),
            (upright(HOME, &[(logo, [0xff; 3])]), Shown::BootScene),
            (upright(HOME, &[(logo, PANEL)]), Shown::BootScene),
            (upright([0x14, 0x11, 0x0f], &[]), Shown::Other),
            (upright([0xff; 3], &[]), Shown::Other),
            (upright(BLACK, &[(logo, [0xff; 3])]), Shown::Other),
            (upright(BLACK, &[([20, 0, 29, 2], [0xff; 3])]), Shown::Other),
            (upright(HOME, &[([10, 10, 160, 100], BLACK)]), Shown::Other),
            (home(), Shown::Screen),
            (
                upright([0x06, 0x07, 0x08], &[([40, 30, 80, 70], PANEL)]),
                Shown::Dimmed,
            ),
            (
                upright([0x0c, 0x0d, 0x0f], &[([40, 30, 80, 70], PANEL)]),
                Shown::Dimmed,
            ),
            (upright([0x0c, 0x04, 0x0f], &[]), Shown::Other),
        ] {
            assert_eq!(picture.shown(), shown);
        }
    }

    #[test]
    fn small_differences_do_not_make_another_picture() {
        let [red, green, blue] = HOME;
        let shade = |step| upright([red + step, green, blue], &[]);
        assert!(shade(0).looks_like(&shade(COLOUR_STEP - 1)));
        assert!(!shade(0).looks_like(&shade(COLOUR_STEP)));
    }

    #[test]
    fn a_written_picture_reads_the_same() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("picture.png");
        let picture = home();
        picture.write_png(File::create(&path)?)?;
        let mode = format!("Virtual-1={}x{}", picture.width, picture.height);
        assert_eq!(Picture::read(&path, &parse(&mode))?.pixels, picture.pixels);
        Ok(())
    }

    #[test]
    fn reads_the_dumps_of_qemu() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("dump.ppm");
        let output = parse("Virtual-1=1920x1080");
        fs::write(&path, b"P6\n2 1\n255\n\x0a\x20\x30\x40\x50\x60")?;
        let picture = Picture::read_ppm(&path, &output)?;
        assert_eq!((picture.width, picture.height), (2, 1));
        assert_eq!(picture.pixels, [[0x0a, 0x20, 0x30], [0x40, 0x50, 0x60]]);
        assert!(picture.looks_like(&Picture::read_ppm(&path, &output)?));

        fs::write(&path, b"P6\n2 1\n255\n\x0a\x20\x30")?;
        assert!(Picture::read_ppm(&path, &output).is_err());
        Ok(())
    }

    #[test]
    fn the_game_must_be_upright() {
        let orientations = [
            PanelOrientation::Normal,
            PanelOrientation::UpsideDown,
            PanelOrientation::LeftSideUp,
            PanelOrientation::RightSideUp,
        ];
        for drawn in orientations {
            for mounted in orientations {
                if drawn.is_sideways() != mounted.is_sideways() {
                    continue;
                }
                let picture = Picture {
                    orientation: mounted,
                    ..picture(drawn, BLACK, &[([5, 0, 155, 10], BAND)])
                };
                assert_eq!(
                    picture.check(Content::Game).is_ok(),
                    drawn == mounted,
                    "drawn for {drawn:?}, mounted {mounted:?}"
                );
            }
        }
    }

    #[test]
    fn the_right_disc_must_be_in_the_drive() {
        let [first, second] = two_discs::COLOURS;
        // The picture is 4:3, between black sides.
        let shown = upright(BLACK, &[([14, 0, 146, 100], first)]);
        assert!(shown.check(Content::Filled(first)).is_ok());
        assert!(shown.check(Content::Filled(second)).is_err());
    }

    #[test]
    fn the_psp_game_has_found_its_save() {
        let shown = |upper| upright(BLACK, &[([0, 0, 160, 50], upper)]);
        let check = |upper| shown(upper).check(Content::PspGame);
        assert!(check(hearth_test_psp::AGAIN).is_ok());
        assert!(check(hearth_test_psp::FIRST).is_err());
    }

    #[test]
    fn screens_differ_and_pictures_of_one_screen_do_not() {
        let screens = [
            game(BAND),
            quick_access(),
            home(),
            lower_screen(WHITE),
            both_screens(WHITE),
        ];
        for (index, screen) in screens.iter().enumerate() {
            for (other_index, other) in screens.iter().enumerate() {
                assert_eq!(screen.shows_other_screen(other), index != other_index);
            }
        }
        assert!(!game(BAND).shows_other_screen(&game([0x52, 0xca, 0x21])));
    }

    #[test]
    fn each_output_has_its_content() {
        let mut panel = parse("Virtual-1=800x1280:right_side_up");
        panel.built_in = true;
        let tv = parse("Virtual-2=1920x1080");
        let docked = [panel, tv];
        let contents = |scenario, outputs: &[Output], name| -> Vec<Content> {
            outputs
                .iter()
                .map(|output| Content::expected(scenario, outputs, output, name))
                .collect()
        };
        assert_eq!(
            contents(Scenario::Boot, &docked, None),
            [Content::Off, Content::Screen]
        );
        assert_eq!(
            contents(Scenario::Boot, &docked[..1], None),
            [Content::Screen]
        );
        assert_eq!(
            contents(Scenario::Play, &docked, None),
            [Content::Off, Content::Game]
        );
        assert_eq!(
            contents(Scenario::RoundTrips, &docked[..1], Some(GAME_PICTURE)),
            [Content::Game]
        );
        assert_eq!(
            contents(Scenario::RoundTrips, &docked[..1], Some("home")),
            [Content::Screen]
        );
        assert_eq!(
            contents(Scenario::Import, &docked[..1], Some(HOME_IMPORTED_PICTURE)),
            [Content::Cover]
        );
        assert_eq!(
            contents(Scenario::WindowsGame, &docked, None),
            [Content::Off, Content::WindowsGame]
        );
        assert_eq!(
            contents(Scenario::Games, &docked, None),
            [Content::Background, Content::Background]
        );
        assert_eq!(
            contents(Scenario::TwoScreens, &docked, None),
            [Content::LowerScreen { held: false }, Content::Game]
        );
        assert_eq!(
            contents(Scenario::TwoScreens, &docked, Some("both-outputs")),
            [Content::LowerScreen { held: true }, Content::Game]
        );
        assert_eq!(
            contents(Scenario::TwoScreens, &docked, Some(PANEL_ALONE_PICTURE)),
            [Content::BothScreens, Content::Off]
        );
        let [first, second] = two_discs::COLOURS.map(Content::Filled);
        for (name, content) in [
            (Some(FIRST_DISC_PICTURE), first),
            (Some("disc-menu"), Content::Screen),
            (Some(SECOND_DISC_PICTURE), second),
            (None, second),
        ] {
            assert_eq!(contents(Scenario::TwoDiscs, &docked[1..], name), [content]);
        }
        let [red, green] = System::MasterSystem.colours().map(Content::Filled);
        for (name, content) in [
            (Some("import"), Content::Screen),
            (Some("master-system"), red),
            (Some("master-system-again"), green),
            (None, green),
        ] {
            assert_eq!(
                contents(Scenario::SeveralConsoles, &docked[1..], name),
                [content]
            );
        }
        assert_eq!(
            contents(Scenario::MachineFit, &docked[1..], None),
            [Content::PspGame]
        );
        let monitors = [parse("Virtual-1=1280x720"), parse("Virtual-2=1280x720")];
        assert_eq!(
            contents(Scenario::Play, &monitors, None),
            [Content::Game, Content::Screen]
        );
    }
}
