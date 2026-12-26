//! The packets of AV1, as the Alliance for Open Media's RTP payload format cuts them: units
//! (OBU) without their size, and parts of units.

/// In the header of a packet: its first unit goes on from the packet before.
const CONTINUES: u8 = 0x80;
/// Its last unit goes on in the next packet.
const UNFINISHED: u8 = 0x40;
/// It is the first of a picture that needs none before it.
const STARTS_WHOLE: u8 = 0x08;

/// In the header of a unit: a second byte follows.
const EXTENSION: u8 = 0x04;
/// In the header of a unit: its size follows.
const HAS_SIZE: u8 = 0x02;

/// The unit that starts each picture, which the packets leave out: a temporal delimiter.
const DELIMITER: [u8; 2] = [0x12, 0x00];

/// Makes a picture of its packets, and tells whether it is whole. None if they make no sense.
pub(super) fn join<'a>(packets: impl Iterator<Item = &'a [u8]>) -> Option<(Vec<u8>, bool)> {
    let mut picture = DELIMITER.to_vec();
    let mut whole = false;
    // The unit whose parts are coming.
    let mut open: Option<Vec<u8>> = None;
    for packet in packets {
        // Only the place of a picture that the sender left out.
        let Some((&header, mut body)) = packet.split_first() else {
            continue;
        };
        whole |= header & STARTS_WHOLE != 0;
        if (header & CONTINUES != 0) != open.is_some() {
            return None;
        }
        // How many units there are; when it is 0, each has its length.
        let count = header >> 4 & 3;
        let mut index = 0;
        while !body.is_empty() {
            index += 1;
            let part = if index == count {
                std::mem::take(&mut body)
            } else {
                let (length, rest) = length(body)?;
                let (part, rest) = rest.split_at_checked(length)?;
                body = rest;
                part
            };
            let mut unit = open.take().unwrap_or_default();
            unit.extend(part);
            if body.is_empty() && header & UNFINISHED != 0 {
                open = Some(unit);
            } else {
                write(&unit, &mut picture)?;
            }
        }
        if count != 0 && index != count {
            return None;
        }
    }
    (open.is_none() && picture.len() > DELIMITER.len()).then_some((picture, whole))
}

/// Whether a picture that needs none before it starts with this packet.
pub(super) fn starts_whole(packet: &[u8]) -> bool {
    packet
        .first()
        .is_some_and(|header| header & (STARTS_WHOLE | CONTINUES) == STARTS_WHOLE)
}

/// Writes a unit with its size, which a decoder needs.
fn write(unit: &[u8], picture: &mut Vec<u8>) -> Option<()> {
    let &header = unit.first()?;
    if header & HAS_SIZE != 0 {
        picture.extend(unit);
        return Some(());
    }
    let (header_bytes, body) =
        unit.split_at_checked(if header & EXTENSION != 0 { 2 } else { 1 })?;
    picture.push(header | HAS_SIZE);
    picture.extend(&header_bytes[1..]);
    let mut size = body.len();
    while size >= 0x80 {
        picture.push(size as u8 | 0x80);
        size >>= 7;
    }
    picture.push(size as u8);
    picture.extend(body);
    Some(())
}

/// Reads a length in LEB128, as long as that of a packet can be.
fn length(bytes: &[u8]) -> Option<(usize, &[u8])> {
    let mut length = 0;
    for (index, &byte) in bytes.iter().enumerate().take(3) {
        length |= usize::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            return Some((length, &bytes[index + 1..]));
        }
    }
    None
}
