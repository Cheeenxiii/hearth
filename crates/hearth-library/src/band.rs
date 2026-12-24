//! The band with the name of its console on the front of a box, which a cover shows without:
//! a player must never read on a game what it ran on.
//!
//! A band is told by measurements of its design alone, never by comparing pictures: along one
//! side, plain paper of a known colour on both sides of a line of letters, each at a known
//! place. What does not have all of them is art. Decisions and the figures behind the
//! measurements are recorded in `docs/adr/0021-game-visuals.md`.

use std::io::Cursor;
use std::ops::{Range, RangeInclusive};

use hearth_games::SystemId;
use png::Transformations;
use tracing::debug;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use crate::cover::{ArtFormat, SIDE_LIMIT};

/// What a cover leaves out on each side, in thousandths of its width or height.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Trim {
    pub left: u16,
    pub top: u16,
    pub right: u16,
    pub bottom: u16,
}

impl Trim {
    /// Whether some of the cover is left to show.
    pub(crate) fn leaves_something(self) -> bool {
        let is_part = |one: u16, other: u16| u32::from(one) + u32::from(other) < 1000;
        is_part(self.left, self.right) && is_part(self.top, self.bottom)
    }
}

type Rgb = [u8; 3];

/// Cells across the width of a cover and down its height. A band is a few dozen of them wide.
const CELLS: usize = 200;

/// Cells from the left that are read: the widest band, moved by [`OFFSETS`].
const STRIP: usize = 54;

/// Cells by which a scan may be off, the most likely first.
const OFFSETS: [isize; 7] = [0, -1, 1, -2, 2, -3, 3];

/// Hundredths of each measured place that must be as the design says.
const CERTAIN: usize = 75;

/// A design of band, along the left side of a box. Places are in cells from the left.
struct Design {
    /// Width of the box, in hundredths of its height.
    ratio: RangeInclusive<u32>,
    paper: fn(Rgb) -> bool,
    ink: fn(Rgb) -> bool,
    /// Plain paper, before and after the letters.
    margins: [Range<usize>; 2],
    letters: Letters,
    end: End,
}

/// Where a band ends.
enum End {
    /// At the first of these columns that is no longer paper, or in their middle when the art
    /// is as pale as the paper.
    Edge(Range<usize>),
    At(usize),
}

struct Letters {
    columns: Range<usize>,
    /// Rows from the top, all along which there are letters.
    rows: Range<usize>,
    /// Hundredths of them that are ink, at least.
    ink: usize,
}

/// Parts of the length of the letters, each of which must hold some.
const PARTS: usize = 6;

/// Hundredths of a part that letters fill, or what stands out from the paper.
const FILLED: RangeInclusive<usize> = 8..=98;

/// Game Boy and Game Boy Color: dark blue on silver.
const GAME_BOY: Design = Design {
    ratio: 80..=120,
    paper: |colour| is_grey(colour) && brightest(colour) > 105,
    ink: |colour @ [r, g, b]| {
        brightest(colour) < 90 || (b > r.saturating_add(20) && b > g.saturating_add(10))
    },
    margins: [0..3, 36..39],
    letters: Letters {
        columns: 10..32,
        rows: 20..185,
        ink: 25,
    },
    end: End::Edge(38..45),
};

/// Game Boy Color in Japan: bright colours on black, on a taller box.
const GAME_BOY_COLOR_JAPAN: Design = Design {
    ratio: 70..=90,
    paper: |colour| brightest(colour) < 60,
    ink: |colour| brightest(colour) > 110,
    margins: [0..3, 25..27],
    letters: Letters {
        columns: 7..23,
        rows: 20..160,
        ink: 30,
    },
    end: End::Edge(26..32),
};

/// Game Boy Advance: silver that bulges to the right, dark letters in its upper half. It has
/// no more paper at its ends where the middle still has some, so it is cut past the bulge.
const GAME_BOY_ADVANCE: Design = Design {
    ratio: 90..=120,
    paper: |colour| is_grey(colour) && brightest(colour) > 85,
    ink: |[r, g, b]| brightest([r, g, b]) < 150 && b.saturating_add(12) >= r,
    margins: [5..8, 33..38],
    letters: Letters {
        columns: 10..30,
        rows: 24..96,
        ink: 25,
    },
    end: End::At(50),
};

/// Genesis: white on red.
const GENESIS: Design = Design {
    ratio: 65..=80,
    paper: |[r, g, b]| r > 105 && g < 85 && b < 95 && r > g.saturating_add(60),
    ink: is_pale,
    margins: [3..8, 34..38],
    letters: Letters {
        columns: 10..32,
        rows: 26..150,
        ink: 20,
    },
    end: End::Edge(38..44),
};

/// Mega Drive in Europe and Japan: white on blue.
const MEGA_DRIVE: Design = Design {
    ratio: 65..=80,
    paper: |[r, _, b]| b > 90 && b > r.saturating_add(40),
    ink: is_pale,
    margins: [2..8, 28..35],
    letters: Letters {
        columns: 10..26,
        rows: 20..180,
        ink: 15,
    },
    end: End::Edge(34..41),
};

/// The designs of the boxes of a system. A Game Boy game often came in the box of the next one.
fn designs(system: SystemId) -> &'static [Design] {
    match system {
        SystemId::Gb | SystemId::Gbc => &[GAME_BOY, GAME_BOY_COLOR_JAPAN],
        SystemId::Gba => &[GAME_BOY_ADVANCE],
        SystemId::Md => &[GENESIS, MEGA_DRIVE],
        _ => &[],
    }
}

/// What the cover in `bytes`, of a game of `system`, leaves out so as not to show the name of
/// its console. Nothing when no band is recognised with certainty, or when the image does not
/// decode, which its reader finds out by itself.
pub(crate) fn trim(system: SystemId, art: ArtFormat, bytes: &[u8]) -> Trim {
    let Some((width, height)) = art.size(bytes) else {
        return Trim::default();
    };
    let mut designs = designs(system)
        .iter()
        .filter(|design| design.ratio.contains(&(100 * width / height)))
        .peekable();
    if designs.peek().is_none() {
        return Trim::default();
    }
    let image = match Image::decode(art, bytes) {
        Ok(image) => image,
        Err(error) => {
            debug!(error, "a cover does not decode");
            return Trim::default();
        }
    };
    let strip = image.strip();
    let left = designs.find_map(|design| design.end_in(&strip));
    Trim {
        left: left.map_or(0, |cells| (cells * 1000 / CELLS) as u16),
        ..Trim::default()
    }
}

impl Design {
    /// The column of `strip` where the art starts after a band of this design, if it has one.
    fn end_in(&self, strip: &Strip) -> Option<usize> {
        let (_, offset) = OFFSETS
            .into_iter()
            .map(|offset| (self.certainty(strip, offset), offset))
            .rev()
            .max_by_key(|&(certainty, _)| certainty)
            .filter(|&(certainty, _)| certainty >= CERTAIN)?;
        match &self.end {
            End::At(column) => Some(column.saturating_add_signed(offset)),
            End::Edge(columns) => {
                let columns = moved(columns, offset);
                let is_art =
                    |column| strip.share(&(column..column + 1), &(0..CELLS), self.paper) < 50;
                let middle = columns.start.midpoint(columns.end);
                // The first cell of art may still hold some of the band.
                let edge = columns.clone().find(|&column| is_art(column));
                Some(edge.map_or(middle, |column| column + 1))
            }
        }
    }

    /// Hundredths of the margins that are paper, the worst of them, for a band `offset` cells
    /// away from its usual place. Zero without letters between them.
    fn certainty(&self, strip: &Strip, offset: isize) -> usize {
        let Letters { columns, rows, ink } = &self.letters;
        let columns = moved(columns, offset);
        let part = rows.len() / PARTS;
        let stands_out = |colour| (self.ink)(colour) || !(self.paper)(colour);
        let are_letters = strip.share(&columns, rows, self.ink) >= *ink
            && (0..PARTS)
                .map(|index| rows.start + index * part)
                .map(|start| strip.share(&columns, &(start..start + part), stands_out))
                .all(|filled| FILLED.contains(&filled));
        if !are_letters {
            return 0;
        }
        self.margins
            .iter()
            .map(|margin| strip.share(&moved(margin, offset), &(0..CELLS), self.paper))
            .min()
            .unwrap_or(0)
    }
}

/// `columns`, `offset` further. What leaves the image is left out, but for one column.
fn moved(columns: &Range<usize>, offset: isize) -> Range<usize> {
    let end = columns.end.saturating_add_signed(offset).max(1);
    columns.start.saturating_add_signed(offset).min(end - 1)..end
}

fn brightest([r, g, b]: Rgb) -> u8 {
    r.max(g).max(b)
}

fn darkest([r, g, b]: Rgb) -> u8 {
    r.min(g).min(b)
}

fn is_grey(colour: Rgb) -> bool {
    brightest(colour) - darkest(colour) < 50
}

/// White, or white mixed with the paper around thin letters.
fn is_pale(colour: Rgb) -> bool {
    let [r, g, _] = colour;
    r.min(g) > 120 && brightest(colour) - darkest(colour) < 110
}

/// The left of a cover, each cell the mean colour of the pixels in it, row after row.
struct Strip(Vec<Rgb>);

impl Strip {
    /// Hundredths of the cells of `columns` and `rows` whose colour is `wanted`.
    fn share(
        &self,
        columns: &Range<usize>,
        rows: &Range<usize>,
        wanted: impl Fn(Rgb) -> bool,
    ) -> usize {
        let found: usize = self.0[rows.start * STRIP..rows.end * STRIP]
            .chunks_exact(STRIP)
            .map(|row| {
                row[columns.clone()]
                    .iter()
                    .filter(|&&cell| wanted(cell))
                    .count()
            })
            .sum();
        100 * found / (columns.len() * rows.len())
    }
}

/// A decoded image.
struct Image {
    width: usize,
    height: usize,
    /// Of each pixel: one for grey, two with alpha, three for colour, four with alpha.
    channels: usize,
    samples: Vec<u8>,
}

impl Image {
    fn decode(art: ArtFormat, bytes: &[u8]) -> Result<Self, String> {
        let image = match art {
            ArtFormat::Png => Self::decode_png(bytes).map_err(|error| error.to_string())?,
            ArtFormat::Jpeg => Self::decode_jpeg(bytes).map_err(|error| error.to_string())?,
        };
        if image.samples.len() < image.width * image.height * image.channels {
            return Err("the image is cut short".to_owned());
        }
        Ok(image)
    }

    fn decode_png(bytes: &[u8]) -> Result<Self, png::DecodingError> {
        let mut decoder = png::Decoder::new_with_limits(
            Cursor::new(bytes),
            png::Limits {
                bytes: 8 * (SIDE_LIMIT * SIDE_LIMIT) as usize,
            },
        );
        decoder.set_transformations(Transformations::normalize_to_color8());
        let mut reader = decoder.read_info()?;
        let size = reader
            .output_buffer_size()
            .ok_or(png::DecodingError::LimitsExceeded)?;
        let mut samples = vec![0; size];
        let frame = reader.next_frame(&mut samples)?;
        Ok(Self {
            width: frame.width as usize,
            height: frame.height as usize,
            channels: frame.color_type.samples(),
            samples,
        })
    }

    fn decode_jpeg(bytes: &[u8]) -> Result<Self, zune_jpeg::errors::DecodeErrors> {
        let options = DecoderOptions::default()
            .set_max_width(SIDE_LIMIT as usize)
            .set_max_height(SIDE_LIMIT as usize)
            .jpeg_set_out_colorspace(ColorSpace::RGB);
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
        let samples = decoder.decode()?;
        let (width, height) = decoder.dimensions().unwrap_or_default();
        Ok(Self {
            width,
            height,
            channels: ColorSpace::RGB.num_components(),
            samples,
        })
    }

    fn strip(&self) -> Strip {
        let pixels = |cell: usize, length: usize| {
            let start = cell * length / CELLS;
            start..((cell + 1) * length / CELLS).max(start + 1)
        };
        let mut cells = Vec::with_capacity(CELLS * STRIP);
        for row in 0..CELLS {
            for column in 0..STRIP {
                let columns = pixels(column, self.width);
                let mut sum = [0; 3];
                let mut count = 0;
                for y in pixels(row, self.height) {
                    let line = y * self.width;
                    for pixel in self.samples[(line + columns.start) * self.channels
                        ..(line + columns.end) * self.channels]
                        .chunks_exact(self.channels)
                    {
                        let colour = match *pixel {
                            [r, g, b, ..] => [r, g, b],
                            [grey, ..] => [grey; 3],
                            [] => continue,
                        };
                        for (sum, sample) in sum.iter_mut().zip(colour) {
                            *sum += u32::from(sample);
                        }
                        count += 1;
                    }
                }
                cells.push(sum.map(|sum| (sum / count) as u8));
            }
        }
        Strip(cells)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const SILVER: Rgb = [200, 200, 205];
    const NAVY: Rgb = [30, 30, 120];
    const RED: Rgb = [200, 20, 30];
    const BLUE: Rgb = [20, 80, 180];
    const WHITE: Rgb = [250, 250, 250];
    const ART: Rgb = [40, 160, 60];

    /// The front of a box of 200 by `height` pixels: art, after a band `width` pixels wide with
    /// lines across `letters`, in place of the name of a console.
    struct Front {
        height: u32,
        paper: Rgb,
        ink: Rgb,
        letters: Range<u32>,
        width: u32,
        art: Rgb,
    }

    const GAME_BOY_FRONT: Front = Front {
        height: 200,
        paper: SILVER,
        ink: NAVY,
        letters: 8..34,
        width: 41,
        art: ART,
    };

    impl Front {
        fn png(&self) -> Result<Vec<u8>, png::EncodingError> {
            let pixels = (0..self.height).flat_map(|y| {
                (0..200).flat_map(move |x| {
                    let is_line = self.letters.contains(&x) && y % 8 < 4;
                    match x {
                        x if x >= self.width => self.art,
                        _ if is_line => self.ink,
                        _ => self.paper,
                    }
                })
            });
            png(200, self.height, &pixels.collect::<Vec<_>>())
        }

        fn left(&self, system: SystemId) -> Result<u16, png::EncodingError> {
            Ok(trim(system, ArtFormat::Png, &self.png()?).left)
        }
    }

    fn png(width: u32, height: u32, samples: &[u8]) -> Result<Vec<u8>, png::EncodingError> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.write_header()?.write_image_data(samples)?;
        Ok(bytes)
    }

    #[test]
    fn the_band_of_each_design_is_left_out_up_to_the_art() -> TestResult {
        assert_eq!(GAME_BOY_FRONT.left(SystemId::Gb)?, 210);
        assert_eq!(GAME_BOY_FRONT.left(SystemId::Gbc)?, 210);
        let japan = Front {
            height: 250,
            paper: [10, 10, 10],
            ink: [240, 200, 40],
            letters: 7..23,
            width: 28,
            ..GAME_BOY_FRONT
        };
        assert_eq!(japan.left(SystemId::Gbc)?, 145);
        for width in [46, 48, 50, 53] {
            let advance = Front {
                letters: 10..30,
                width,
                ..GAME_BOY_FRONT
            };
            assert_eq!(advance.left(SystemId::Gba)?, 250);
        }
        let genesis = Front {
            height: 280,
            paper: RED,
            ink: WHITE,
            letters: 10..32,
            width: 40,
            ..GAME_BOY_FRONT
        };
        assert_eq!(genesis.left(SystemId::Md)?, 205);
        let mega_drive = Front {
            height: 280,
            paper: BLUE,
            ink: WHITE,
            letters: 10..26,
            width: 37,
            ..GAME_BOY_FRONT
        };
        assert_eq!(mega_drive.left(SystemId::Md)?, 190);
        Ok(())
    }

    #[test]
    fn a_scan_that_is_a_little_off_and_art_as_pale_as_the_band_are_trimmed() -> TestResult {
        let off = Front {
            letters: 6..32,
            width: 39,
            ..GAME_BOY_FRONT
        };
        assert_eq!(off.left(SystemId::Gb)?, 200);
        let pale = Front {
            art: WHITE,
            ..GAME_BOY_FRONT
        };
        assert!((190..=225).contains(&pale.left(SystemId::Gb)?));
        Ok(())
    }

    #[test]
    fn a_front_without_all_of_a_band_shows_whole() -> TestResult {
        let whole = [
            (
                "no letters",
                Front {
                    letters: 0..0,
                    ..GAME_BOY_FRONT
                },
            ),
            (
                "letters up to the edge",
                Front {
                    letters: 0..34,
                    ..GAME_BOY_FRONT
                },
            ),
            (
                "letters up to the art",
                Front {
                    letters: 8..41,
                    ..GAME_BOY_FRONT
                },
            ),
            (
                "other ink",
                Front {
                    ink: RED,
                    ..GAME_BOY_FRONT
                },
            ),
            (
                "other paper",
                Front {
                    paper: ART,
                    ..GAME_BOY_FRONT
                },
            ),
            (
                "a taller box",
                Front {
                    height: 280,
                    ..GAME_BOY_FRONT
                },
            ),
            (
                "no band",
                Front {
                    width: 0,
                    ..GAME_BOY_FRONT
                },
            ),
        ];
        for (name, front) in whole {
            assert_eq!(front.left(SystemId::Gb)?, 0, "{name}");
        }
        assert_eq!(GAME_BOY_FRONT.left(SystemId::Snes)?, 0);
        Ok(())
    }

    /// A picture that has the colours and the margins of a band, but not all along.
    #[test]
    fn ink_in_one_place_is_no_letters() -> TestResult {
        let samples: Vec<u8> = (0..200)
            .flat_map(|y| (0..200).map(move |x| (x, y)))
            .flat_map(|(x, y)| match x {
                41.. => ART,
                8..34 if y < 100 => NAVY,
                _ => SILVER,
            })
            .collect();
        let image = png(200, 200, &samples)?;
        assert_eq!(trim(SystemId::Gb, ArtFormat::Png, &image), Trim::default());
        Ok(())
    }

    #[test]
    fn a_jpeg_is_read_as_a_png_is() {
        let jpeg = include_bytes!("../tests/covers/band.jpg");
        assert_eq!(trim(SystemId::Gb, ArtFormat::Jpeg, jpeg).left, 210);
        assert_eq!(trim(SystemId::Gb, ArtFormat::Png, jpeg), Trim::default());
    }

    #[test]
    fn tiny_grey_and_damaged_images_show_whole() -> TestResult {
        for (width, height) in [(1, 1), (3, 3), (4, 5)] {
            let samples = vec![200; (3 * width * height) as usize];
            let image = png(width, height, &samples)?;
            assert_eq!(trim(SystemId::Gb, ArtFormat::Png, &image), Trim::default());
        }
        let mut grey = Vec::new();
        let mut encoder = png::Encoder::new(&mut grey, 20, 20);
        encoder.set_depth(png::BitDepth::One);
        encoder.write_header()?.write_image_data(&[0x55; 3 * 20])?;
        assert_eq!(trim(SystemId::Gb, ArtFormat::Png, &grey), Trim::default());
        let image = GAME_BOY_FRONT.png()?;
        for length in [0, 8, 40, image.len() / 2] {
            assert_eq!(
                trim(SystemId::Gb, ArtFormat::Png, &image[..length]),
                Trim::default()
            );
        }
        Ok(())
    }

    #[test]
    fn a_trim_leaves_something_of_the_cover() {
        let trim = |left, right| Trim {
            left,
            right,
            ..Trim::default()
        };
        assert!(trim(500, 499).leaves_something());
        assert!(!trim(500, 500).leaves_something());
        assert!(!trim(u16::MAX, u16::MAX).leaves_something());
    }
}
