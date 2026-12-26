//! From the byte stream of an encoder, where start codes separate the units, to the units
//! that an MP4 file holds, each after its length.

use std::sync::Arc;

const SLICE: u8 = 1;
const KEY_SLICE: u8 = 5;
const SEQUENCE_PARAMETERS: u8 = 7;
const PICTURE_PARAMETERS: u8 = 8;
const DELIMITER: u8 = 9;
const FILLER: u8 = 12;

/// The size of the pictures of an encoder, and the parameters that decode them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFormat {
    pub(super) width: u16,
    pub(super) height: u16,
    /// The sequence and picture parameter sets.
    pub(super) sequence: Vec<u8>,
    pub(super) picture: Vec<u8>,
}

impl VideoFormat {
    /// `parameters` holds a sequence and a picture parameter set, in the byte stream format.
    /// `None` when one of them is missing.
    pub fn new(width: u16, height: u16, parameters: &[u8]) -> Option<Self> {
        let unit = |kind| units(parameters).find(|unit| kind_of(unit) == Some(kind));
        Self::of_units(
            width,
            height,
            unit(SEQUENCE_PARAMETERS)?,
            unit(PICTURE_PARAMETERS)?,
        )
    }

    pub(super) fn of_units(
        width: u16,
        height: u16,
        sequence: &[u8],
        picture: &[u8],
    ) -> Option<Self> {
        // The header of the first gives the profile and the level.
        let is_whole = width > 0
            && height > 0
            && sequence.len() >= 4
            && kind_of(sequence) == Some(SEQUENCE_PARAMETERS)
            && kind_of(picture) == Some(PICTURE_PARAMETERS)
            && [sequence, picture].map(|unit| u16::try_from(unit.len()).is_ok()) == [true; 2];
        is_whole.then(|| Self {
            width,
            height,
            sequence: sequence.to_owned(),
            picture: picture.to_owned(),
        })
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }
}

/// An encoded picture as the file holds it: its units, each after its length in four bytes.
#[derive(Debug, Clone)]
pub(crate) struct Picture {
    pub(crate) data: Arc<[u8]>,
    /// Whether decoding can start here.
    pub(crate) is_key: bool,
}

impl Picture {
    /// `None` when `stream` holds no picture. The parameters are left out, since the file has
    /// them once, and so is what only a byte stream needs.
    pub(crate) fn of_stream(stream: &[u8]) -> Option<Self> {
        let mut data = Vec::with_capacity(stream.len() + 16);
        let (mut is_picture, mut is_key) = (false, false);
        for unit in units(stream) {
            let kind = kind_of(unit)?;
            if [SEQUENCE_PARAMETERS, PICTURE_PARAMETERS, DELIMITER, FILLER].contains(&kind) {
                continue;
            }
            is_key |= kind == KEY_SLICE;
            is_picture |= (SLICE..=KEY_SLICE).contains(&kind);
            data.extend(u32::try_from(unit.len()).ok()?.to_be_bytes());
            data.extend(unit);
        }
        is_picture.then(|| Self {
            data: data.into(),
            is_key,
        })
    }
}

/// Turns the units of a picture of the file into a byte stream, in place; false when they do
/// not fill it exactly.
pub(super) fn to_stream(picture: &mut [u8]) -> bool {
    let mut at = 0;
    while let Some((length, after)) = picture[at..].split_first_chunk_mut::<4>() {
        let size = u32::from_be_bytes(*length) as usize;
        if size > after.len() {
            return false;
        }
        *length = START_CODE;
        at += START_CODE.len() + size;
    }
    at == picture.len()
}

pub(super) const START_CODE: [u8; 4] = [0, 0, 0, 1];

fn kind_of(unit: &[u8]) -> Option<u8> {
    unit.first().map(|header| header & 0x1f)
}

/// The units of a byte stream, without the empty ones.
fn units(stream: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = after_start_code(stream);
    std::iter::from_fn(move || {
        let from = rest?;
        rest = after_start_code(from);
        let end = rest.map_or(from.len(), |next| from.len() - next.len() - 3);
        // A unit never ends with a zero: those after it belong to the stream.
        let end = from[..end].iter().rposition(|&byte| byte != 0);
        Some(&from[..end.map_or(0, |last| last + 1)])
    })
    .filter(|unit| !unit.is_empty())
}

fn after_start_code(stream: &[u8]) -> Option<&[u8]> {
    let at = stream.windows(3).position(|bytes| bytes == [0, 0, 1])?;
    Some(&stream[at + 3..])
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARAMETERS: &[u8] = b"\0\0\0\x01\x67\x42\xc0\x1f\x01\0\0\x01\x68\xce";

    #[test]
    fn parameters_are_found_in_a_stream() -> Result<(), &'static str> {
        let format = VideoFormat::new(1280, 720, PARAMETERS).ok_or("no parameters")?;
        assert_eq!((format.width(), format.height()), (1280, 720));
        assert_eq!(format.sequence, b"\x67\x42\xc0\x1f\x01");
        assert_eq!(format.picture, b"\x68\xce");
        for missing in [&PARAMETERS[..9], &PARAMETERS[9..], b"", b"\0\0\x01"] {
            assert_eq!(VideoFormat::new(1280, 720, missing), None);
        }
        assert_eq!(VideoFormat::new(0, 720, PARAMETERS), None);
        Ok(())
    }

    #[test]
    fn a_picture_keeps_its_slices_only() -> Result<(), &'static str> {
        let slices = b"\0\0\0\x01\x65\x01\0\0\x03\x01\0\0\x01\x65\x02\0\0\0";
        let stream = [b"\0\0\0\x01\x09\x10", PARAMETERS, slices].concat();
        let picture = Picture::of_stream(&stream).ok_or("no picture")?;
        assert!(picture.is_key);
        let expected = b"\0\0\0\x06\x65\x01\0\0\x03\x01\0\0\0\x02\x65\x02";
        assert_eq!(*picture.data, *expected);
        let mut data = expected.to_vec();
        assert!(to_stream(&mut data));
        assert_eq!(data, b"\0\0\0\x01\x65\x01\0\0\x03\x01\0\0\0\x01\x65\x02");
        Ok(())
    }

    #[test]
    fn what_is_not_a_picture_is_none() {
        for stream in [b"".as_slice(), b"\x65\x01", PARAMETERS, b"\0\0\x01\0\0\x01"] {
            assert!(Picture::of_stream(stream).is_none(), "{stream:?}");
        }
        let predicted = Picture::of_stream(b"\0\0\x01\x41\x9a");
        assert!(predicted.is_some_and(|picture| !picture.is_key));
    }

    #[test]
    fn units_that_do_not_fill_a_picture_are_refused() {
        for damaged in [b"\0\0\0\x03\x65\x01".as_slice(), b"\0\0\0\x01\x65\0", b"\0"] {
            assert!(!to_stream(&mut damaged.to_vec()), "{damaged:?}");
        }
    }
}
