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
