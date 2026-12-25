//! Pictures in memory, their PNG files, and the small ones of the page.

use std::io::{self, BufWriter, Write};

use png::{BitDepth, ColorType, Compression, Encoder, EncodingError};

use crate::title::PNG_KEYWORD;

/// A picture of a game, opaque: its alpha counts for nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    width: u32,
    height: u32,
    /// Red, green, blue and alpha, a byte each, from the top left, without padding.
    rgba: Vec<u8>,
}

impl Picture {
    /// `None` when `rgba` does not hold exactly the pixels of that size, or none.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let pixels = (width as usize).checked_mul(height as usize)?;
        let is_whole = pixels > 0 && pixels.checked_mul(4)? == rgba.len();
        is_whole.then_some(Self {
            width,
            height,
            rgba,
        })
    }

    /// Bytes of the picture without its alpha, about the most that its file can take.
    pub(crate) fn bytes(&self) -> u64 {
        self.rgba.len() as u64 / 4 * 3
    }

    pub(crate) fn write_png(&self, file: impl Write, title: Option<&str>) -> io::Result<()> {
        let rgb: Vec<u8> = self
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[red, green, blue, _]| [red, green, blue])
            .collect();
        let mut file = BufWriter::new(file);
        let mut encoder = Encoder::new(&mut file, self.width, self.height);
        encoder.set_color(ColorType::Rgb);
        encoder.set_depth(BitDepth::Eight);
        encoder.set_compression(Compression::Fast);
        if let Some(title) = title {
            encoder
                .add_itxt_chunk(PNG_KEYWORD.to_owned(), title.to_owned())
                .map_err(encoding)?;
        }
        let mut writer = encoder.write_header().map_err(encoding)?;
        writer.write_image_data(&rgb).map_err(encoding)?;
        writer.finish().map_err(encoding)?;
        file.flush()
    }

    /// The picture at a `width`, its shape kept; as it is when it is no wider. Each pixel is
    /// the mean of those it stands for.
    pub(crate) fn shrunk(&self, width: u32) -> Self {
        if self.width <= width {
            return self.clone();
        }
        let from = [self.width as usize, self.height as usize];
        let to = [width as usize, (from[1] * width as usize / from[0]).max(1)];
        let pixels = self.rgba.as_chunks::<4>().0;
        let mut rgba = Vec::with_capacity(to[0] * to[1] * 4);
        for y in 0..to[1] {
            let rows = y * from[1] / to[1]..(y + 1) * from[1] / to[1];
            for x in 0..to[0] {
                let columns = x * from[0] / to[0]..(x + 1) * from[0] / to[0];
                let mut sums = [0; 3];
                for row in rows.clone() {
                    let start = row * from[0];
                    for pixel in &pixels[start + columns.start..start + columns.end] {
                        for (sum, &value) in sums.iter_mut().zip(pixel) {
                            *sum += usize::from(value);
                        }
                    }
                }
                let count = rows.len() * columns.len();
                rgba.extend(sums.map(|sum| (sum / count) as u8));
                rgba.push(u8::MAX);
            }
        }
        Self {
            width: to[0] as u32,
            height: to[1] as u32,
            rgba,
        }
    }
}

fn encoding(error: EncodingError) -> io::Error {
    match error {
        EncodingError::IoError(error) => error,
        error => io::Error::other(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_has_all_its_pixels() {
        assert!(Picture::new(2, 1, vec![0; 8]).is_some());
        assert!(Picture::new(2, 1, vec![0; 7]).is_none());
        assert!(Picture::new(0, 0, Vec::new()).is_none());
        assert!(Picture::new(u32::MAX, u32::MAX, Vec::new()).is_none());
    }

    #[test]
    fn a_small_picture_keeps_the_shape_and_the_mean_colours() {
        let columns = |count: usize| -> Vec<u8> {
            let row = [[0, 100, 200, 0], [100, 200, 0, 255]].concat();
            row.repeat(count)
        };
        let small = |width, height, count| {
            Picture::new(width, height, columns(count)).map(|picture| picture.shrunk(3))
        };
        let grey = |width: u32, height: u32| {
            let pixels = (width * height) as usize;
            Picture::new(width, height, [50, 150, 100, 255].repeat(pixels))
        };
        assert_eq!(small(6, 4, 12), grey(3, 2));
        assert_eq!(small(12, 1, 6), grey(3, 1), "never without a row");
        assert_eq!(small(2, 1, 1), Picture::new(2, 1, columns(1)));
    }

    #[test]
    fn a_width_that_does_not_divide_takes_every_pixel_once() {
        let rgba = [10u8, 20, 30, 40, 50, 60, 70]
            .iter()
            .flat_map(|&value| [value, value, value, 255])
            .collect();
        let small = Picture::new(7, 1, rgba).map(|picture| picture.shrunk(3).rgba);
        let expected = [15u8, 35, 60]
            .iter()
            .flat_map(|&value| [value, value, value, 255])
            .collect();
        assert_eq!(small, Some(expected));
    }
}
