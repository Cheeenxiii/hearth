//! Covers: any usual image of the player becomes one that the console accepts
//! ([ADR 0021](../../../docs/adr/0021-game-visuals.md)).

use std::fs::File;
use std::io::{self, BufReader, Cursor, Read as _};
use std::path::Path;

use hearth_game_files::cover::{ArtFormat, COVER_LIMIT, SIDE_LIMIT};
use hearth_game_files::scan::Candidate;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder as _, ImageFormat, ImageReader, Limits, Rgb, RgbImage};

/// Largest image file read, in bytes.
const FILE_LIMIT: u64 = 128 << 20;

/// The quality of a cover too large to stay without loss, out of 100.
const QUALITY: u8 = 92;

/// Why an image cannot be a cover.
#[derive(Debug, thiserror::Error)]
pub enum CoverError {
    #[error("the cover cannot be read")]
    Io(#[from] io::Error),
    #[error("the cover is not an image that can be read")]
    Image(#[source] image::ImageError),
    #[error("the cover is too large")]
    TooLarge,
}

/// The cover in the image at `path`: the file as it is when the console accepts it, or else
/// made again within its limits.
pub(crate) fn read(path: &Path) -> Result<(ArtFormat, Vec<u8>), CoverError> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(FILE_LIMIT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > FILE_LIMIT {
        return Err(CoverError::TooLarge);
    }
    fit(bytes)
}

/// The cover that came with a game. As on the console, an image that cannot be one never costs
/// the player the game.
pub(crate) fn of_game(game: &Candidate) -> Option<(ArtFormat, Vec<u8>)> {
    let image = &game.cover.as_ref()?.at;
    let bytes = image.read(game.path(), None, FILE_LIMIT).ok()?;
    fit(bytes).ok()
}

/// The image in `bytes`, within the limits of the console.
pub(crate) fn fit(bytes: Vec<u8>) -> Result<(ArtFormat, Vec<u8>), CoverError> {
    let accepted = [ArtFormat::Png, ArtFormat::Jpeg]
        .into_iter()
        .find(|format| format.accepts(&bytes));
    match accepted {
        Some(format) if bytes.len() as u64 <= COVER_LIMIT => Ok((format, bytes)),
        _ => remake(&bytes),
    }
}

fn remake(bytes: &[u8]) -> Result<(ArtFormat, Vec<u8>), CoverError> {
    let mut limits = Limits::default();
    let mut decoder = ImageReader::new(BufReader::new(Cursor::new(bytes)))
        .with_guessed_format()?
        .into_decoder()
        .map_err(CoverError::Image)?;
    // A small file can declare any size.
    limits
        .reserve(decoder.total_bytes())
        .and_then(|()| decoder.set_limits(limits))
        .map_err(|_| CoverError::TooLarge)?;
    let orientation = decoder.orientation().map_err(CoverError::Image)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(CoverError::Image)?;
    image.apply_orientation(orientation);
    if image.width().max(image.height()) > SIDE_LIMIT {
        image = image.resize(SIDE_LIMIT, SIDE_LIMIT, FilterType::Lanczos3);
    }

    let image = image.into_rgba8();
    let mut png = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .map_err(CoverError::Image)?;
    if png.len() as u64 <= COVER_LIMIT {
        return Ok((ArtFormat::Png, png));
    }
    let mut jpeg = Vec::new();
    // JPEG has no transparency: the image goes on black.
    let opaque = RgbImage::from_fn(image.width(), image.height(), |x, y| {
        let [red, green, blue, alpha] = image.get_pixel(x, y).0;
        Rgb([red, green, blue].map(|color| (u16::from(color) * u16::from(alpha) / 255) as u8))
    });
    opaque
        .write_with_encoder(JpegEncoder::new_with_quality(&mut jpeg, QUALITY))
        .map_err(CoverError::Image)?;
    if jpeg.len() as u64 > COVER_LIMIT {
        return Err(CoverError::TooLarge);
    }
    Ok((ArtFormat::Jpeg, jpeg))
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), CoverError>;

    fn image(width: u32, height: u32, format: ImageFormat) -> Result<Vec<u8>, CoverError> {
        let mut bytes = Vec::new();
        // No two pixels near each other are alike, so that it stays large.
        let mut state = 1_u32;
        let image = RgbImage::from_fn(width, height, |_, _| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            image::Rgb([(state >> 24) as u8, (state >> 16) as u8, (state >> 8) as u8])
        });
        image
            .write_to(&mut Cursor::new(&mut bytes), format)
            .map_err(CoverError::Image)?;
        Ok(bytes)
    }

    #[test]
    fn an_image_that_the_console_accepts_stays_as_it_is() -> TestResult {
        for (format, art) in [
            (ImageFormat::Png, ArtFormat::Png),
            (ImageFormat::Jpeg, ArtFormat::Jpeg),
        ] {
            let bytes = image(30, 40, format)?;
            assert_eq!(fit(bytes.clone())?, (art, bytes));
        }
        Ok(())
    }

    #[test]
    fn an_image_of_another_format_or_size_is_made_again() -> TestResult {
        for (width, height, format) in [
            (30, 40, ImageFormat::WebP),
            (30, 40, ImageFormat::Gif),
            (30, 40, ImageFormat::Bmp),
            (5000, 20, ImageFormat::Png),
        ] {
            let (art, bytes) = fit(image(width, height, format)?)?;
            assert_eq!(art, ArtFormat::Png);
            assert!(art.accepts(&bytes), "{format:?}");
        }
        Ok(())
    }

    #[test]
    fn a_heavy_image_becomes_a_jpeg() -> TestResult {
        let (art, bytes) = fit(image(2000, 1800, ImageFormat::Bmp)?)?;
        assert_eq!(art, ArtFormat::Jpeg);
        assert!(art.accepts(&bytes) && bytes.len() as u64 <= COVER_LIMIT);
        Ok(())
    }

    #[test]
    fn an_image_that_would_fill_the_memory_is_refused() -> TestResult {
        let mut bytes = image(30, 40, ImageFormat::Bmp)?;
        for side in [18, 22] {
            bytes[side..side + 4].copy_from_slice(&30_000_u32.to_le_bytes());
        }
        assert!(matches!(fit(bytes), Err(CoverError::TooLarge)));
        Ok(())
    }

    #[test]
    fn what_is_no_image_is_refused() {
        assert!(matches!(fit(b"a text".to_vec()), Err(CoverError::Image(_))));
    }
}
