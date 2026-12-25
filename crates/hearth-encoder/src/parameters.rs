//! Finds the parameter sets at the start of a key picture.

use hearth_ffmpeg::Codec;

/// The parameter sets of a key picture, as they are in it.
pub fn of(codec: Codec, picture: &[u8]) -> Vec<u8> {
    match codec {
        Codec::H264 => units(picture)
            .map_while(|unit| Some((unit, unit.get(3)? & 0x1f)))
            // Up to the first slice.
            .take_while(|(_, kind)| !(1..=5).contains(kind))
            .filter(|(_, kind)| matches!(kind, 7 | 8))
            .flat_map(|(unit, _)| start(unit))
            .collect(),
        Codec::Hevc => units(picture)
            .map_while(|unit| Some((unit, (unit.get(3)? >> 1) & 0x3f)))
            .take_while(|(_, kind)| *kind >= 32)
            .filter(|(_, kind)| matches!(kind, 32..=34))
            .flat_map(|(unit, _)| start(unit))
            .collect(),
        Codec::Av1 => sequence_header(picture).unwrap_or_default().to_vec(),
    }
}

/// `unit` with the longer code before it, which the first ones of a picture have.
fn start(unit: &[u8]) -> impl Iterator<Item = u8> + '_ {
    std::iter::once(0).chain(unit.iter().copied())
}

/// The units of Annex B, each with the three bytes of the code before it.
fn units(stream: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut next = code(stream, 0);
    std::iter::from_fn(move || {
        let from = next?;
        next = code(stream, from + 3);
        let unit = &stream[from..next.unwrap_or(stream.len())];
        // The zeros after a unit are of no unit, or of a longer code.
        let length = unit.iter().rposition(|&byte| byte != 0)? + 1;
        Some(&unit[..length])
    })
}

/// Where the next code is.
fn code(stream: &[u8], from: usize) -> Option<usize> {
    let found = stream
        .get(from..)?
        .windows(3)
        .position(|window| window == [0, 0, 1])?;
    Some(from + found)
}

/// The sequence header of a picture of AV1, with its own header.
fn sequence_header(mut stream: &[u8]) -> Option<&[u8]> {
    loop {
        let &first = stream.first()?;
        let header = if first & 0x04 == 0 { 1 } else { 2 };
        // An encoder writes the size of each unit.
        if first & 0x02 == 0 {
            return None;
        }
        let mut size = 0;
        let mut end = header;
        for shift in (0..56).step_by(7) {
            let &byte = stream.get(end)?;
            size |= usize::from(byte & 0x7f) << shift;
            end += 1;
            if byte & 0x80 == 0 {
                break;
            }
        }
        let (unit, rest) = stream.split_at_checked(end.checked_add(size)?)?;
        if (first >> 3) & 0x0f == 1 {
            return Some(unit);
        }
        stream = rest;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn those_of_h264_are_the_ones_before_the_first_slice() {
        let picture = [
            // An access unit delimiter, an SPS after the shorter code, a PPS and a slice.
            &[0, 0, 0, 1, 0x09, 0xf0][..],
            &[0, 0, 1, 0x67, 0x42, 0, 0, 3, 1],
            &[0, 0, 0, 1, 0x68, 0xce],
            &[0, 0, 1, 0x65, 0x88],
            &[0, 0, 1, 0x68, 0xff],
        ]
        .concat();
        let sets = [0, 0, 0, 1, 0x67, 0x42, 0, 0, 3, 1, 0, 0, 0, 1, 0x68, 0xce];
        assert_eq!(of(Codec::H264, &picture), sets);
        assert!(of(Codec::H264, &[0, 0, 1]).is_empty());
        assert!(of(Codec::H264, &[]).is_empty());
    }

    /// A grey picture of 64x64, by x265.
    #[test]
    fn those_of_hevc_are_three() {
        let picture = [
            0, 0, 0, 1, 0x40, 0x01, 0x0c, 0x01, 0xff, 0xff, 0x01, 0x60, 0, 0, 3, 0, 0x90, 0, 0, 3,
            0, 0, 3, 0, 0x1e, 0x95, 0x98, 0x09, 0, 0, 0, 1, 0x42, 0x01, 0x01, 0x01, 0x60, 0, 0, 3,
            0, 0x90, 0, 0, 3, 0, 0, 3, 0, 0x1e, 0xa0, 0x20, 0x81, 0x05, 0x96, 0x56, 0x69, 0x24,
            0xca, 0xf0, 0x16, 0x80, 0x80, 0, 0, 3, 0, 0x80, 0, 0, 0x0c, 0x84, 0, 0, 0, 1, 0x44,
            0x01, 0xc1, 0x72, 0xb4, 0x22, 0x40, 0, 0, 1, 0x28, 0x01, 0xaf, 0x1d, 0x80, 0xf7, 0x01,
            0x5b, 0xd6, 0xbe, 0xcc, 0xf0,
        ];
        assert_eq!(of(Codec::Hevc, &picture), picture[..83]);
    }

    /// The same, by libaom.
    #[test]
    fn that_of_av1_is_its_sequence_header() {
        let picture = [
            0x12, 0, 0x0a, 0x0a, 0, 0, 0, 2, 0xaf, 0xff, 0x9b, 0x5f, 0x20, 0x08, 0x32, 0x0b, 0x10,
            0, 0xc0, 0, 0, 2, 0x80, 0, 0, 9, 0xac,
        ];
        assert_eq!(of(Codec::Av1, &picture), picture[2..14]);
        assert!(of(Codec::Av1, &picture[..13]).is_empty());
        assert!(of(Codec::Av1, &[]).is_empty());
    }
}
