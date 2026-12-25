use std::sync::Arc;
use std::time::Instant;

use super::{ASKING, Assembler, Codec, LARGEST, MOST_PACKETS, PATIENCE};

/// A picture of three packets: the first has an SPS, or is a slice that refers to another one.
fn picture(assembler: &mut Assembler, now: Instant, number: u64, whole: bool, missing: &[u64]) {
    let first: &[u8] = if whole { &[0x67, 1] } else { &[0x41, 1] };
    let kind = if whole { 5 } else { 1 };
    let packets = [first, &[0x7c, 0x80 | kind, 2], &[0x7c, 0x40 | kind, 3]];
    for (at, packet) in (0..).zip(packets) {
        if !missing.contains(&at) {
            let number = number * 3 + at;
            assembler.push(now, number, number / 3, at == 2, Arc::from(packet));
        }
    }
}

fn times(assembler: &mut Assembler) -> Vec<u64> {
    std::iter::from_fn(|| assembler.pop())
        .map(|(_, _, time)| time)
        .collect()
}

#[test]
fn nothing_is_given_that_refers_to_what_is_missing() {
    let start = Instant::now();
    let mut assembler = Assembler::new(Codec::H264);
    picture(&mut assembler, start, 0, false, &[]);
    assert_eq!(times(&mut assembler), [] as [u64; 0]);
    assert!(assembler.asks(start));
    assert!(!assembler.asks(start));

    picture(&mut assembler, start, 1, true, &[]);
    picture(&mut assembler, start, 2, false, &[1]);
    picture(&mut assembler, start, 3, false, &[]);
    assert_eq!(times(&mut assembler), [1]);

    // The missing part is waited for, then a whole picture is asked for again and again.
    assert!(!assembler.asks(start));
    assert_eq!(assembler.wake(), Some(start + PATIENCE));
    assert!(assembler.asks(start + PATIENCE));
    assert_eq!(assembler.wake(), Some(start + PATIENCE + ASKING));
    assert!(assembler.asks(start + PATIENCE + ASKING));

    // It comes at last, before the whole one.
    let late = Arc::from([0x7c, 0x81, 2]);
    assembler.push(start, 2 * 3 + 1, 2, false, late);
    assert_eq!(times(&mut assembler), [2, 3]);
    assert_eq!(assembler.wake(), None);

    // A whole one does not wait for those before it, which are then too late.
    picture(&mut assembler, start, 4, false, &[0]);
    picture(&mut assembler, start, 5, true, &[]);
    assert_eq!(times(&mut assembler), [5]);
    picture(&mut assembler, start, 4, false, &[]);
    assert_eq!(times(&mut assembler), [] as [u64; 0]);

    // One that the decoder refuses is followed by a whole one.
    assembler.refuse();
    picture(&mut assembler, start, 6, false, &[]);
    assert_eq!(times(&mut assembler), [] as [u64; 0]);
    assert!(assembler.asks(start));
}

#[test]
fn a_picture_that_makes_no_sense_is_dropped() {
    let start = Instant::now();
    // The parts of a unit without the first, and one that goes on after the end.
    for broken in [
        &[0x7c, 0x05, 2][..],
        &[0x7c, 0xc5, 2],
        &[0x78, 0, 9],
        &[0x7f],
    ] {
        let mut assembler = Assembler::new(Codec::H264);
        assembler.push(start, 0, 0, false, Arc::from([0x67, 1]));
        assembler.push(start, 1, 0, false, Arc::from(broken));
        assembler.push(start, 2, 0, true, Arc::from([0x7c, 0x45, 3]));
        assert_eq!(times(&mut assembler), [] as [u64; 0], "{broken:?}");
        picture(&mut assembler, start, 1, true, &[]);
        assert_eq!(times(&mut assembler), [1]);
    }
}

#[test]
fn what_waits_is_bounded() {
    let start = Instant::now();
    let mut assembler = Assembler::new(Codec::H264);
    for number in 0..10_000 {
        // Each could start a whole picture, which never ends.
        assembler.push(start, number, number, false, Arc::from([0x67; 1200]));
        assert_eq!(times(&mut assembler), [] as [u64; 0]);
        assert!(assembler.packets.len() <= MOST_PACKETS && assembler.bytes <= LARGEST);
    }
}
