//! Covers of games found on a drive: the cover a package names, or an image beside the
//! game file with the same name (`Zelda.sfc` and `Zelda.png`), in a folder of the drive
//! or of a ZIP archive. Decisions are recorded in `docs/adr/0021-game-visuals.md`.
//!
//! A cover is checked before it is shown or installed: a PNG or JPEG image of at most
//! [`COVER_LIMIT`] bytes, no side over [`SIDE_LIMIT`] pixels, not animated, and a JPEG of
//! at most [`SCAN_LIMIT`] scans. Only the structure is read; decoding is the shell's.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::format;
use crate::package::{self, Archive, PackageError};

/// Largest cover image accepted, in bytes.
pub(crate) const COVER_LIMIT: u64 = 8 * 1024 * 1024;

/// Longest side of a cover accepted, in pixels.
pub(crate) const SIDE_LIMIT: u32 = 4096;

/// Most scans of a JPEG cover accepted. A decoder passes over the whole image for each
/// scan, which can take a few bytes of the file; progressive encoders write about ten.
const SCAN_LIMIT: usize = 100;

/// Image formats of covers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArtFormat {
    Png,
    Jpeg,
}

impl ArtFormat {
    pub(crate) fn of_name(name: &str) -> Option<Self> {
        match format::extension_of(name)?.as_str() {
            "png" => Some(Self::Png),
            "jpg" | "jpeg" => Some(Self::Jpeg),
            _ => None,
        }
    }

    /// The format stored under `extension` by [`ArtFormat::extension`].
    pub(crate) fn of_extension(extension: &str) -> Option<Self> {
        match extension {
            "png" => Some(Self::Png),
            "jpg" => Some(Self::Jpeg),
            _ => None,
        }
    }

    pub(crate) fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }

    /// Whether `bytes` are a still image of this format, no side of which is zero or
    /// over [`SIDE_LIMIT`].
    pub(crate) fn accepts(self, bytes: &[u8]) -> bool {
        let size = match self {
            Self::Png => png_size(bytes),
            Self::Jpeg => jpeg_size(bytes),
        };
        size.is_some_and(|(width, height)| {
            (1..=SIDE_LIMIT).contains(&width) && (1..=SIDE_LIMIT).contains(&height)
        })
    }
}

/// The size of a PNG image, `None` when it is malformed or animated (APNG declares its
/// animation in an `acTL` chunk before the first image data).
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut chunks = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let mut size = None;
    loop {
        let length = usize::try_from(be_u32(chunks, 0)?).ok()?;
        let kind = chunks.get(4..8)?;
        let data = chunks.get(8..8usize.checked_add(length)?)?;
        match (kind, size) {
            (b"IHDR", None) if length == 13 => size = Some((be_u32(data, 0)?, be_u32(data, 4)?)),
            (_, None) | (b"acTL", Some(_)) => return None,
            (b"IDAT", Some(size)) => return Some(size),
            _ => {}
        }
        chunks = chunks.get(length.checked_add(12)?..)?;
    }
}

/// The size of a JPEG image, from its first start-of-frame segment, `None` when it is
/// malformed or not 8-bit Huffman-coded baseline, extended or progressive (`SOF0` to
/// `SOF2`), or when it may have more than [`SCAN_LIMIT`] scans. Every start-of-scan
/// marker counts wherever it stands, so that a decoder which recovers from malformed
/// segments never finds more scans than were counted.
/// A height of zero, deferred to a later segment, is returned as such and refused.
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let scans = bytes.windows(2).filter(|pair| *pair == [0xff, 0xda]);
    if scans.count() > SCAN_LIMIT {
        return None;
    }
    let mut at = bytes.strip_prefix(&[0xff, 0xd8])?;
    loop {
        let marker_at = at.iter().position(|&byte| byte != 0xff)?;
        if marker_at == 0 {
            return None;
        }
        let marker = at[marker_at];
        at = &at[marker_at + 1..];
        match marker {
            0x01 | 0xd0..=0xd7 => continue,
            0xd8..=0xda => return None,
            _ => {}
        }
        let length = usize::from(be_u16(at, 0)?);
        let segment = at.get(2..length)?;
        if matches!(marker, 0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            return None;
        }
        if matches!(marker, 0xc0..=0xc2) {
            if segment.first() != Some(&8) {
                return None;
            }
            let height = be_u16(segment, 1)?;
            let width = be_u16(segment, 3)?;
            return Some((u32::from(width), u32::from(height)));
        }
        at = at.get(length..)?;
    }
}

fn be_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Where a candidate's cover is, and its format.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Cover {
    pub at: CoverAt,
    pub art: ArtFormat,
    /// Named by the candidate's package, so a cover that fails damages the package.
    pub declared: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum CoverAt {
    /// A file on the drive.
    File(PathBuf),
    /// An entry of the archive at the candidate's path.
    Entry(usize),
}

impl Cover {
    /// Reads and checks the cover of the candidate at `source`. An entry is read from
    /// `archive`, the archive at `source` when the caller has it open, or else from the
    /// archive opened here. A cover that fails the checks of [`ArtFormat::accepts`] is
    /// damaged.
    pub(crate) fn read(
        &self,
        source: &Path,
        archive: Option<&mut Archive>,
    ) -> Result<Vec<u8>, PackageError> {
        let bytes = match &self.at {
            CoverAt::File(path) => read_limited(File::open(path).map_err(package::from_io)?)?,
            CoverAt::Entry(index) => {
                let mut opened = None;
                let archive = match archive {
                    Some(archive) => archive,
                    None => opened.insert(package::open(source)?),
                };
                read_limited(archive.by_index(*index).map_err(package::from_zip)?)?
            }
        };
        if bytes.len() as u64 > COVER_LIMIT || !self.art.accepts(&bytes) {
            return Err(PackageError::Damaged);
        }
        Ok(bytes)
    }
}

fn read_limited(reader: impl Read) -> Result<Vec<u8>, PackageError> {
    let mut bytes = Vec::new();
    reader
        .take(COVER_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(package::from_io)?;
    Ok(bytes)
}

/// The images of one folder, by lowercase name without extension, so that a game file
/// finds the image that shares its name whatever the case of either. When several images
/// share a name (`Zelda.png` and `zelda.jpg`), a PNG is preferred, then the name that
/// sorts first, so the choice does not depend on the order of the folder. The choice is
/// by name alone: an image that fails its checks when read is not replaced by another.
pub(crate) struct Images<T>(HashMap<String, Image<T>>);

struct Image<T> {
    name: String,
    art: ArtFormat,
    at: T,
}

impl<T> Image<T> {
    /// The image with the lowest rank is kept: a PNG first, then the first name.
    fn rank(&self) -> (bool, &str) {
        (self.art != ArtFormat::Png, &self.name)
    }
}

impl<T> Default for Images<T> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<T> Images<T> {
    /// Adds `name` if it is named as a PNG or JPEG image. Its size is checked when it is
    /// read.
    pub(crate) fn add(&mut self, name: &str, at: T) {
        let Some(art) = ArtFormat::of_name(name) else {
            return;
        };
        let image = Image {
            name: name.to_owned(),
            art,
            at,
        };
        match self.0.entry(key(name)) {
            Entry::Occupied(mut kept) => {
                if image.rank() < kept.get().rank() {
                    kept.insert(image);
                }
            }
            Entry::Vacant(slot) => {
                slot.insert(image);
            }
        }
    }

    /// The image sharing the name of the file `name`, and its format.
    pub(crate) fn beside(&self, name: &str) -> Option<(&T, ArtFormat)> {
        self.0.get(&key(name)).map(|image| (&image.at, image.art))
    }
}

/// The folder and the name without extension, lowercase.
fn key(name: &str) -> String {
    let base = format::base_name(name);
    let folder = &name[..name.len() - base.len()];
    format!("{folder}{}", format::stem(name))
        .replace('\\', "/")
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32, chunks: &[&[u8; 4]]) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8; 4], data: &[u8]| {
            bytes.extend(u32::try_from(data.len()).unwrap_or(u32::MAX).to_be_bytes());
            bytes.extend(kind);
            bytes.extend(data);
            bytes.extend([0; 4]);
        };
        let mut header = width.to_be_bytes().to_vec();
        header.extend(height.to_be_bytes());
        header.extend([8, 6, 0, 0, 0]);
        chunk(b"IHDR", &header);
        for kind in chunks {
            chunk(kind, &[0; 8]);
        }
        chunk(b"IDAT", &[0; 4]);
        bytes
    }

    fn jpeg(width: u16, height: u16) -> Vec<u8> {
        let mut bytes = vec![
            0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xff, 0xc2, 0, 11, 8,
        ];
        bytes.extend(height.to_be_bytes());
        bytes.extend(width.to_be_bytes());
        bytes.extend([1, 1, 0x11, 0]);
        bytes
    }

    #[test]
    fn still_images_within_the_side_limit_are_accepted() {
        assert!(ArtFormat::Png.accepts(&png(512, 512, &[b"tEXt"])));
        assert!(ArtFormat::Png.accepts(&png(SIDE_LIMIT, 1, &[])));
        assert!(ArtFormat::Jpeg.accepts(&jpeg(640, 480)));
        assert!(ArtFormat::Jpeg.accepts(&jpeg(1, 4096)));
    }

    #[test]
    fn oversized_animated_and_malformed_images_are_refused() {
        assert!(!ArtFormat::Png.accepts(&png(SIDE_LIMIT + 1, 512, &[])));
        assert!(!ArtFormat::Png.accepts(&png(0, 512, &[])));
        assert!(!ArtFormat::Png.accepts(&png(512, 512, &[b"acTL"])));
        assert!(!ArtFormat::Jpeg.accepts(&jpeg(4097, 10)));
        assert!(!ArtFormat::Jpeg.accepts(&jpeg(10, 0)));
        let mut arithmetic = jpeg(64, 64);
        arithmetic[10] = 0xca;
        assert!(!ArtFormat::Jpeg.accepts(&arithmetic));
        let mut twelve_bits = jpeg(64, 64);
        twelve_bits[13] = 12;
        assert!(!ArtFormat::Jpeg.accepts(&twelve_bits));
        assert!(!ArtFormat::Jpeg.accepts(&png(512, 512, &[])));
        assert!(!ArtFormat::Png.accepts(&jpeg(512, 512)));
        let truncated = png(512, 512, &[]);
        assert!(!ArtFormat::Png.accepts(&truncated[..truncated.len() - 10]));
        assert!(!ArtFormat::Jpeg.accepts(&jpeg(512, 512)[..12]));
        assert!(!ArtFormat::Png.accepts(b"\x89PNG\r\n\x1a\n\xff\xff\xff\xffIHDR"));
    }

    #[test]
    fn a_jpeg_with_too_many_scans_is_refused() {
        let with_scans = |count: usize| {
            let mut bytes = jpeg(4096, 4096);
            for _ in 0..count {
                bytes.extend([0xff, 0xda, 0, 8, 1, 1, 0, 0, 0, 0, 0]);
            }
            bytes.extend([0xff, 0xd9]);
            bytes
        };
        assert!(ArtFormat::Jpeg.accepts(&with_scans(SCAN_LIMIT)));
        assert!(!ArtFormat::Jpeg.accepts(&with_scans(SCAN_LIMIT + 1)));
    }

    #[test]
    fn images_match_files_by_folder_and_name_in_any_case() {
        let mut images = Images::default();
        images.add("roms/Zelda (USA).PNG", 1);
        images.add("roms/Metroid.jpeg", 2);
        images.add("roms/Notes.txt", 4);
        assert_eq!(
            images.beside("roms/zelda (usa).sfc"),
            Some((&1, ArtFormat::Png))
        );
        assert_eq!(
            images.beside("roms/Metroid.gba"),
            Some((&2, ArtFormat::Jpeg))
        );
        assert_eq!(images.beside("other/Metroid.gba"), None);
        assert_eq!(
            images.beside("roms\\Metroid.gba"),
            Some((&2, ArtFormat::Jpeg))
        );
        assert_eq!(images.beside("roms/Notes.sfc"), None);
    }

    #[test]
    fn the_image_chosen_among_namesakes_does_not_depend_on_order() {
        let names = ["Zelda.jpg", "zelda.png", "Zelda.png", "ZELDA.jpeg"];
        for rotation in 0..names.len() {
            let mut images = Images::default();
            for name in names.iter().cycle().skip(rotation).take(names.len()) {
                images.add(name, *name);
            }
            assert_eq!(
                images.beside("zelda.sfc"),
                Some((&"Zelda.png", ArtFormat::Png))
            );
        }
    }
}
