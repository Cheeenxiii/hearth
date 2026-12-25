//! The packets of H.264 (RFC 6184, packetization mode 1) and of HEVC (RFC 7798): a unit each,
//! several together, or a part of one.

/// Before each unit of the Annex B format.
const START: [u8; 4] = [0, 0, 0, 1];

/// What sets the two apart.
pub(super) trait Format {
    /// Bytes of the header of a unit.
    const HEADER: usize;
    /// Several units in a packet.
    const TOGETHER: u8;
    /// A part of a unit.
    const PART: u8;

    fn kind(header: &[u8]) -> u8;
    /// Whether a packet of this kind is a unit by itself.
    fn is_unit(kind: u8) -> bool;
    /// Whether a unit of this kind is of a picture that needs none before it.
    fn is_whole(kind: u8) -> bool;
    /// Whether a unit of this kind comes only before such a picture.
    fn is_parameters(kind: u8) -> bool;
    /// Writes the header of a unit of the kind `kind`, from that of a packet with a part of it.
    fn write_header(packet: &[u8], kind: u8, unit: &mut Vec<u8>);
}

pub(super) struct H264;

impl Format for H264 {
    const HEADER: usize = 1;
    const TOGETHER: u8 = 24;
    const PART: u8 = 28;

    fn kind(header: &[u8]) -> u8 {
        header[0] & 0x1f
    }

    fn is_unit(kind: u8) -> bool {
        (1..24).contains(&kind)
    }

    fn is_whole(kind: u8) -> bool {
        kind == 5
    }

    fn is_parameters(kind: u8) -> bool {
        kind == 7
    }

    fn write_header(packet: &[u8], kind: u8, unit: &mut Vec<u8>) {
        unit.push(packet[0] & 0x60 | kind);
    }
}

pub(super) struct Hevc;

impl Format for Hevc {
    const HEADER: usize = 2;
    const TOGETHER: u8 = 48;
    const PART: u8 = 49;

    fn kind(header: &[u8]) -> u8 {
        header[0] >> 1 & 0x3f
    }

    fn is_unit(kind: u8) -> bool {
        kind < 48
    }

    fn is_whole(kind: u8) -> bool {
        (16..24).contains(&kind)
    }

    fn is_parameters(kind: u8) -> bool {
        matches!(kind, 32 | 33)
    }

    fn write_header(packet: &[u8], kind: u8, unit: &mut Vec<u8>) {
        unit.extend([packet[0] & 0x81 | kind << 1, packet[1]]);
    }
}

/// Makes a picture of its packets, and tells whether it is whole. None if they make no sense.
pub(super) fn join<'a, F: Format>(
    packets: impl Iterator<Item = &'a [u8]>,
) -> Option<(Vec<u8>, bool)> {
    let mut picture = Vec::new();
    let mut whole = false;
    // The kind of the unit whose parts are coming.
    let mut open = None;
    for packet in packets {
        // Only the place of a picture that the sender left out.
        if packet.is_empty() {
            continue;
        }
        let (header, body) = packet.split_at_checked(F::HEADER)?;
        let kind = F::kind(header);
        if kind == F::PART {
            let (&part, body) = body.split_first()?;
            let (first, last) = (part & 0x80 != 0, part & 0x40 != 0);
            let kind = part & if F::HEADER == 1 { 0x1f } else { 0x3f };
            if !F::is_unit(kind) || first == open.is_some() || (!first && open != Some(kind)) {
                return None;
            }
            if first {
                picture.extend(START);
                F::write_header(header, kind, &mut picture);
                whole |= F::is_whole(kind);
            }
            picture.extend(body);
            open = (!last).then_some(kind);
            continue;
        }
        if open.is_some() {
            return None;
        }
        if kind == F::TOGETHER {
            for unit in Units(body) {
                let unit = unit?;
                whole |= F::is_whole(F::kind(unit.get(..F::HEADER)?));
                picture.extend(START);
                picture.extend(unit);
            }
        } else if F::is_unit(kind) {
            whole |= F::is_whole(kind);
            picture.extend(START);
            picture.extend(packet);
        } else {
            return None;
        }
    }
    (open.is_none() && !picture.is_empty()).then_some((picture, whole))
}

/// Whether a picture that needs none before it can start with this packet.
pub(super) fn starts_whole<F: Format>(packet: &[u8]) -> bool {
    let Some((header, body)) = packet.split_at_checked(F::HEADER) else {
        return false;
    };
    let first = match F::kind(header) {
        kind if kind == F::TOGETHER => match Units(body).next() {
            Some(Some(unit)) if unit.len() >= F::HEADER => F::kind(unit),
            _ => return false,
        },
        kind => kind,
    };
    F::is_parameters(first)
}

/// The units of a packet of several, each after its length. None for one that is cut.
struct Units<'a>(&'a [u8]);

impl<'a> Iterator for Units<'a> {
    type Item = Option<&'a [u8]>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let unit = self
            .0
            .split_first_chunk()
            .and_then(|(&length, rest)| rest.split_at_checked(u16::from_be_bytes(length).into()));
        self.0 = unit.map_or(&[], |(_, rest)| rest);
        Some(unit.map(|(unit, _)| unit))
    }
}
