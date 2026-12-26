//! What goes between two Hearths and not to a browser: HEVC and AV1.

use std::time::{Duration, Instant};

use anyhow::Result;
use hearth_stream::{Codec, GuestEvent, Picture};

use crate::network::{Meeting, Way};

/// Eight pictures of 320x180, the first and the fifth whole, from libx265 and libaom.
const HEVC: &[u8] = include_bytes!("samples/picture.hevc");
const AV1: &[u8] = include_bytes!("samples/picture.obu");

/// The units of Annex B, without the codes between them.
fn units(stream: &[u8]) -> Vec<&[u8]> {
    let codes: Vec<_> = stream
        .windows(3)
        .enumerate()
        .filter(|(_, bytes)| *bytes == [0, 0, 1])
        .map(|(place, _)| place)
        .collect();
    let ends = codes.iter().skip(1).copied().chain([stream.len()]);
    let units = codes
        .iter()
        .zip(ends)
        .map(|(start, end)| &stream[start + 3..end]);
    // The last zero is of a code of four bytes.
    units
        .map(|unit| unit.strip_suffix(&[0]).unwrap_or(unit))
        .collect()
}

/// Sends the pictures, and gives those that come.
fn sent(codec: Codec, pictures: &[&[u8]]) -> Result<Vec<Picture>> {
    let start = Instant::now();
    let mut pair = Meeting::new(codec)?.pair(start, Way::new(), Way::new())?;
    pair.run_for(Duration::from_secs(1));
    for (number, data) in (0..).zip(pictures) {
        let picture = Picture {
            data: (*data).into(),
            whole: number % 4 == 0,
            time: Duration::from_millis(33) * number,
        };
        pair.host(|host, now| host.picture(now, &picture));
        pair.run_for(Duration::from_millis(33));
    }
    let events = pair.guest_events().into_iter();
    let pictures = events.filter_map(|event| match event {
        GuestEvent::Picture(picture) => Some(picture),
        _ => None,
    });
    Ok(pictures.collect())
}

#[test]
fn hevc_comes_as_it_was() -> Result<()> {
    /// The unit before each picture, which does not travel.
    const DELIMITER: [u8; 4] = [0, 0, 1, 35 << 1];
    let starts = HEVC.windows(4).enumerate();
    let starts = starts.filter(|(_, bytes)| *bytes == DELIMITER);
    let mut places: Vec<_> = starts.map(|(place, _)| place).collect();
    places.push(HEVC.len());
    let pictures: Vec<_> = places.windows(2).map(|at| &HEVC[at[0]..at[1]]).collect();
    assert_eq!(pictures.len(), 8);

    let came = sent(Codec::Hevc, &pictures)?;
    assert_eq!(came.len(), 8);
    for (number, (picture, original)) in came.iter().zip(&pictures).enumerate() {
        assert_eq!(picture.whole, number % 4 == 0);
        assert_eq!(units(&picture.data), units(original)[1..]);
    }
    Ok(())
}

#[test]
fn av1_comes_as_it_was() -> Result<()> {
    const DELIMITER: [u8; 2] = [0x12, 0];
    // The units have their sizes: a header, the size, the rest.
    let mut places = Vec::new();
    let mut place = 0;
    while place < AV1.len() {
        if AV1[place..].starts_with(&DELIMITER) {
            places.push(place);
        }
        let (mut size, mut shift, mut at) = (0, 0, place + 1);
        loop {
            size |= usize::from(AV1[at] & 0x7f) << shift;
            shift += 7;
            at += 1;
            if AV1[at - 1] & 0x80 == 0 {
                break;
            }
        }
        place = at + size;
    }
    places.push(AV1.len());
    let pictures: Vec<_> = places.windows(2).map(|at| &AV1[at[0]..at[1]]).collect();
    assert_eq!(pictures.len(), 8);

    let came = sent(Codec::Av1, &pictures)?;
    assert_eq!(came.len(), 8);
    for (number, (picture, original)) in came.iter().zip(&pictures).enumerate() {
        assert_eq!(picture.whole, number % 4 == 0);
        assert_eq!(&*picture.data, *original);
    }
    Ok(())
}
