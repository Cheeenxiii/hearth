//! The title of the game that a file of the album holds. A damaged file has none.

use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::ops::Range;

use png::{Decoder, DecodingError, Limits};

/// The keyword that the PNG specification gives a title.
pub(crate) const PNG_KEYWORD: &str = "Title";

/// Most memory that reading what precedes the pixels of a picture may take, in bytes.
const PNG_LIMIT: usize = 1 << 20;
/// Longest title of a clip, in bytes.
pub(crate) const TITLE_LIMIT: u64 = 4096;
/// Most boxes of a clip passed over in search of one.
const BOX_LIMIT: usize = 1024;

/// The title in the `iTXt` chunk before the pixels.
pub(crate) fn of_png(file: impl Read + Seek) -> io::Result<Option<String>> {
    let decoder = Decoder::new_with_limits(BufReader::new(file), Limits { bytes: PNG_LIMIT });
    let reader = match decoder.read_info() {
        Ok(reader) => reader,
        Err(DecodingError::IoError(error)) => return Err(error),
        Err(error) => return Err(io::Error::other(error)),
    };
    let texts = &reader.info().utf8_text;
    let title = texts.iter().find(|text| text.keyword == PNG_KEYWORD);
    Ok(title.and_then(|title| title.get_text().ok()))
}

/// The title in the metadata that MP4 files have from iTunes, which every player reads:
/// `moov/udta/meta/ilst/©nam/data`.
pub(crate) fn of_mp4(mut file: impl Read + Seek) -> io::Result<Option<String>> {
    let mut within = 0..file.seek(SeekFrom::End(0))?;
    // Bytes between the header of each box and the boxes in it.
    let path: [(&[u8; 4], u64); 6] = [
        (b"moov", 0),
        (b"udta", 0),
        (b"meta", 4),
        (b"ilst", 0),
        (b"\xa9nam", 0),
        (b"data", 8),
    ];
    for (kind, skipped) in path {
        let Some(found) = find(&mut file, within, kind)? else {
            return Ok(None);
        };
        within = found.start.saturating_add(skipped)..found.end;
    }
    let length = within.end.saturating_sub(within.start);
    if length > TITLE_LIMIT {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(within.start))?;
    let mut title = Vec::new();
    file.take(length).read_to_end(&mut title)?;
    Ok(String::from_utf8(title).ok())
}

/// What the first box of a `kind` holds, among the boxes that follow one another `within` a
/// range.
pub(crate) fn find(
    file: &mut (impl Read + Seek),
    within: Range<u64>,
    kind: &[u8; 4],
) -> io::Result<Option<Range<u64>>> {
    let mut at = within.start;
    for _ in 0..BOX_LIMIT {
        let left = within.end.saturating_sub(at);
        if left < 8 {
            return Ok(None);
        }
        file.seek(SeekFrom::Start(at))?;
        let mut size = [0; 4];
        let mut found = [0; 4];
        file.read_exact(&mut size)?;
        file.read_exact(&mut found)?;
        let (header, size) = match u32::from_be_bytes(size) {
            0 => (8, left),
            1 if left < 16 => return Ok(None),
            1 => {
                let mut size = [0; 8];
                file.read_exact(&mut size)?;
                (16, u64::from_be_bytes(size))
            }
            size => (8, u64::from(size)),
        };
        if size < header || size > left {
            return Ok(None);
        }
        if found == *kind {
            return Ok(Some(at + header..at + size));
        }
        at += size;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn boxed(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
        let size = u32::try_from(content.len() + 8).unwrap_or(0);
        [&size.to_be_bytes(), kind.as_slice(), content].concat()
    }

    fn clip(title: &[u8]) -> Vec<u8> {
        let data = boxed(b"data", &[&[0, 0, 0, 1, 0, 0, 0, 0], title].concat());
        let list = [
            boxed(b"\xa9too", &boxed(b"data", b"\0\0\0\x01\0\0\0\0Hearth")),
            boxed(b"\xa9nam", &data),
        ];
        let handler = boxed(b"hdlr", &[0; 25]);
        let list = boxed(b"ilst", &list.concat());
        let meta = boxed(b"meta", &[&[0; 4], handler.as_slice(), &list].concat());
        let movie = [boxed(b"mvhd", &[0; 100]), boxed(b"udta", &meta)];
        let mut large = vec![0, 0, 0, 1];
        large.extend(b"mdat");
        large.extend(24u64.to_be_bytes());
        large.extend([0; 8]);
        [
            boxed(b"ftyp", b"isom"),
            large,
            boxed(b"moov", &movie.concat()),
        ]
        .concat()
    }

    #[test]
    fn a_clip_gives_its_title() -> io::Result<()> {
        let title = of_mp4(Cursor::new(clip("Zelda é".as_bytes())))?;
        assert_eq!(title.as_deref(), Some("Zelda é"));
        assert_eq!(of_mp4(Cursor::new(clip(&[0xff])))?, None);
        assert_eq!(of_mp4(Cursor::new(clip(&[b'a'; 5000])))?, None);
        assert_eq!(of_mp4(Cursor::new(boxed(b"moov", b"")))?, None);
        Ok(())
    }

    #[test]
    fn a_damaged_clip_never_ends_the_program() {
        let clip = clip(b"Zelda");
        for length in 0..clip.len() {
            // What it says of a clip cut there does not count.
            let _ = of_mp4(Cursor::new(&clip[..length]));
        }
        for at in 0..clip.len() {
            for value in [0, 1, 0xff] {
                let mut damaged = clip.clone();
                damaged[at] = value;
                let _ = of_mp4(Cursor::new(damaged));
            }
        }
        let endless = boxed(b"free", b"").repeat(10 * BOX_LIMIT);
        assert!(matches!(of_mp4(Cursor::new(endless)), Ok(None)));
    }

    #[test]
    fn a_damaged_picture_has_no_title() {
        assert!(of_png(Cursor::new(b"\x89PNG\r\n\x1a\n")).is_err());
        assert!(of_png(Cursor::new(b"")).is_err());
    }
}
