use super::super::tests::{apply, corrupted, truncated};
use super::*;

const GAME: &[u8] = b"abcdefghijklmnop";

/// The example of RFC 3284, section 3.
const EXAMPLE: &[u8] = b"abcdwxyzefghefghefghefghzzzz";

/// Appends `value`, as section 2 of the RFC encodes it.
fn push_integer(patch: &mut Vec<u8>, value: u64) {
    let length = (u64::BITS - value.leading_zeros()).div_ceil(7).max(1);
    for index in (0..length).rev() {
        let more = if index > 0 { 0x80 } else { 0 };
        patch.push((value >> (7 * index)) as u8 & 0x7f | more);
    }
}

struct Window<'a> {
    flags: u8,
    segment: [u64; 2],
    size: u64,
    compressed: u8,
    /// The data, the instructions and the addresses.
    sections: [&'a [u8]; 3],
    /// What the checksum is made from.
    result: &'a [u8],
}

impl Window<'_> {
    fn push(&self, patch: &mut Vec<u8>) {
        patch.push(self.flags);
        if self.flags & (FROM_GAME | FROM_OUTPUT) != 0 {
            self.segment
                .iter()
                .for_each(|&value| push_integer(patch, value));
        }
        let mut delta = Vec::new();
        push_integer(&mut delta, self.size);
        delta.push(self.compressed);
        for section in self.sections {
            push_integer(&mut delta, section.len() as u64);
        }
        if self.flags & HAS_CHECKSUM != 0 {
            delta.extend(adler2::adler32_slice(self.result).to_be_bytes());
        }
        push_integer(patch, (delta.len() + self.sections.concat().len()) as u64);
        patch.extend(delta);
        patch.extend(self.sections.concat());
    }
}

fn patch(header: &[u8], windows: &[Window]) -> Vec<u8> {
    let mut patch = [MAGIC, &[0], header].concat();
    windows.iter().for_each(|window| window.push(&mut patch));
    patch
}

/// `COPY 4,0  ADD 4,wxyz  COPY 4,4  COPY 12,24  RUN 4,z`.
const EXAMPLE_WINDOW: Window = Window {
    flags: FROM_GAME | HAS_CHECKSUM,
    segment: [16, 0],
    size: 28,
    compressed: 0,
    sections: [b"wxyzz", &[20, 5, 20, 28, 0, 4], &[0, 4, 24]],
    result: EXAMPLE,
};

#[test]
fn the_example_of_the_rfc_is_made() -> Result<(), PatchError> {
    let (result, verified) = apply(&patch(&[0], &[EXAMPLE_WINDOW]), GAME)?;
    assert_eq!(result, EXAMPLE);
    assert_eq!(verified, Verified::Yes);
    Ok(())
}

#[test]
fn a_window_without_a_checksum_makes_the_result_unverified() -> Result<(), PatchError> {
    let unchecked = Window {
        flags: FROM_GAME,
        ..EXAMPLE_WINDOW
    };
    let (result, verified) = apply(&patch(&[0], &[EXAMPLE_WINDOW, unchecked]), GAME)?;
    assert_eq!(result, [EXAMPLE, EXAMPLE].concat());
    assert_eq!(verified, Verified::No);
    Ok(())
}

#[test]
fn a_window_copies_from_anywhere_in_the_game_or_in_the_result() -> Result<(), PatchError> {
    let windows = [
        // The size of the copy follows its code.
        Window {
            segment: [6, 10],
            size: 5,
            sections: [b"", &[19, 5], &[1]],
            result: b"lmnop",
            ..EXAMPLE_WINDOW
        },
        Window {
            flags: FROM_OUTPUT | HAS_CHECKSUM,
            segment: [4, 1],
            size: 5,
            sections: [b"!", &[247], &[0]],
            result: b"mnop!",
            ..EXAMPLE_WINDOW
        },
        Window {
            flags: HAS_CHECKSUM,
            size: 3,
            sections: [b"end", &[4], b""],
            result: b"end",
            ..EXAMPLE_WINDOW
        },
    ];
    let (result, verified) = apply(&patch(&[0], &windows), GAME)?;
    assert_eq!(result, b"lmnopmnop!end");
    assert_eq!(verified, Verified::Yes);
    Ok(())
}

#[test]
fn the_header_of_the_application_is_ignored() -> Result<(), PatchError> {
    let header = [
        HAS_APPLICATION_HEADER,
        7,
        b'a',
        b'/',
        b'/',
        b'b',
        b'/',
        0,
        0,
    ];
    let (result, _) = apply(&patch(&header, &[EXAMPLE_WINDOW]), GAME)?;
    assert_eq!(result, EXAMPLE);
    Ok(())
}

#[test]
fn another_game_is_refused() {
    let patch = patch(&[0], &[EXAMPLE_WINDOW]);
    for game in [&b"abcdefgXijklmnop"[..], b"abcdef", b""] {
        assert!(matches!(apply(&patch, game), Err(PatchError::WrongGame)));
    }
}

#[test]
fn a_part_that_is_not_supported_is_named() {
    for (compressor, expected) in [(1, "DJW"), (16, "FGK")] {
        let applied = apply(&patch(&[HAS_COMPRESSOR, compressor], &[]), GAME);
        assert!(
            matches!(applied, Err(PatchError::UnsupportedCompression(name)) if name == expected)
        );
    }
    for header in [&[HAS_COMPRESSOR, 3][..], &[HAS_CODE_TABLE, 5]] {
        assert!(matches!(
            apply(&patch(header, &[]), GAME),
            Err(PatchError::Unsupported)
        ));
    }
    assert!(matches!(
        apply(b"\xd6\xc3\xc4S\0", GAME),
        Err(PatchError::Unsupported)
    ));
}

#[test]
fn a_window_that_contradicts_itself_is_damaged() {
    for window in [
        Window {
            flags: FROM_GAME | FROM_OUTPUT,
            ..EXAMPLE_WINDOW
        },
        Window {
            flags: 8,
            ..EXAMPLE_WINDOW
        },
        Window {
            compressed: 1,
            ..EXAMPLE_WINDOW
        },
        Window {
            size: 27,
            ..EXAMPLE_WINDOW
        },
        Window {
            size: 29,
            ..EXAMPLE_WINDOW
        },
        // Data, then an address, that no instruction uses.
        Window {
            sections: [b"wxyzzz", &[20, 5, 20, 28, 0, 4], &[0, 4, 24]],
            ..EXAMPLE_WINDOW
        },
        Window {
            sections: [b"wxyzz", &[20, 5, 20, 28, 0, 4], &[0, 4, 24, 0]],
            ..EXAMPLE_WINDOW
        },
        // A copy that starts in the segment and ends in the window.
        Window {
            size: 8,
            sections: [b"wxyz", &[5, 20], &[14]],
            ..EXAMPLE_WINDOW
        },
        // A segment past the end of any file, and one of the result, which is empty.
        Window {
            segment: [u64::MAX, u64::MAX],
            ..EXAMPLE_WINDOW
        },
        Window {
            flags: FROM_OUTPUT,
            ..EXAMPLE_WINDOW
        },
        // A copy without a segment, before anything is made.
        Window {
            flags: 0,
            size: 4,
            sections: [b"", &[20], &[0]],
            ..EXAMPLE_WINDOW
        },
    ] {
        let applied = apply(&patch(&[0], &[window]), GAME);
        assert!(matches!(applied, Err(PatchError::Damaged)), "{applied:?}");
    }
}

#[test]
fn a_size_over_the_limit_is_refused() {
    let window = Window {
        size: WINDOW_LIMIT + 1,
        ..EXAMPLE_WINDOW
    };
    let applied = apply(&patch(&[0], &[window]), GAME);
    assert!(matches!(applied, Err(PatchError::TooLarge)));
}

/// The start of an XZ stream without checksums, up to its data in LZMA2. `dictionary` is the
/// code of the size of its dictionary.
fn xz(dictionary: u8) -> Vec<u8> {
    let mut stream = b"\xfd7zXZ\0\0\0".to_vec();
    stream.extend(crc32fast::hash(&[0, 0]).to_le_bytes());
    let block = [2, 0, 0x21, 1, dictionary, 0, 0, 0];
    stream.extend(block);
    stream.extend(crc32fast::hash(&block).to_le_bytes());
    stream
}

/// `bytes` as a piece of LZMA2 that is not compressed. The first of a stream resets its
/// dictionary.
fn piece(bytes: &[u8], is_first: bool) -> Vec<u8> {
    let size = (bytes.len() - 1) as u16;
    let mut piece = vec![if is_first { 1 } else { 2 }];
    piece.extend(size.to_be_bytes());
    piece.extend(bytes);
    piece
}

/// A compressed section of `size` bytes.
fn section(size: u64, parts: &[&[u8]]) -> Vec<u8> {
    let mut section = Vec::new();
    push_integer(&mut section, size);
    section.extend(parts.concat());
    section
}

#[test]
fn a_compressed_stream_goes_on_from_window_to_window() -> Result<(), PatchError> {
    let [data, instructions, addresses] = EXAMPLE_WINDOW.sections;
    let first = section(5, &[&xz(0), &piece(data, true)]);
    let second = section(5, &[&piece(data, false)]);
    let coded = section(6, &[&xz(0), &piece(instructions, true)]);
    let windows = [
        Window {
            compressed: 0b011,
            sections: [&first, &coded, addresses],
            ..EXAMPLE_WINDOW
        },
        Window {
            compressed: 0b001,
            sections: [&second, instructions, addresses],
            ..EXAMPLE_WINDOW
        },
    ];
    let patch = patch(&[HAS_COMPRESSOR, 2], &windows);
    let (result, verified) = apply(&patch, GAME)?;
    assert_eq!(result, [EXAMPLE, EXAMPLE].concat());
    assert_eq!(verified, Verified::Yes);
    for (_, outcome) in truncated(&patch, GAME).chain(corrupted(&patch, GAME)) {
        assert!(!matches!(outcome, Ok((result, _)) if result.len() > 2 * EXAMPLE.len()));
    }
    Ok(())
}

/// Written by xdelta3 3.0.11 (`xdelta3 -e -A -W 16384 -s game patched`), with its default
/// compression, in two windows.
const REAL: &[u8] = include_bytes!("xdelta3.vcdiff");

#[test]
fn a_patch_of_xdelta3_is_applied() -> Result<(), PatchError> {
    let game: Vec<u8> = (0..20_000_u32).map(|at| (at * at / 7) as u8).collect();
    let patched: Vec<u8> = (0..)
        .zip(game.chunks(1000))
        .flat_map(|(n, part)| {
            let line = format!("line {} of the translation;", n * n);
            [part, line.as_bytes()].concat()
        })
        .collect();
    let (result, verified) = apply(REAL, &game)?;
    assert_eq!(result, patched);
    assert_eq!(verified, Verified::Yes);
    for (at, outcome) in truncated(REAL, &game).chain(corrupted(REAL, &game)) {
        if let Ok((result, Verified::Yes)) = outcome {
            assert!(patched.starts_with(&result), "{at}");
        }
    }
    Ok(())
}

#[test]
fn a_compressed_section_that_is_not_its_size_is_damaged() {
    let [data, instructions, addresses] = EXAMPLE_WINDOW.sections;
    let stream = [xz(0), piece(data, true)].concat();
    for (size, dictionary_too_large) in [(4, false), (6, false), (5, true)] {
        let mut stream = stream.clone();
        if dictionary_too_large {
            stream = [xz(40), piece(data, true)].concat();
        }
        let compressed = section(size, &[&stream]);
        let window = Window {
            compressed: 1,
            sections: [&compressed, instructions, addresses],
            ..EXAMPLE_WINDOW
        };
        let applied = apply(&patch(&[HAS_COMPRESSOR, 2], &[window]), GAME);
        match dictionary_too_large {
            false => assert!(matches!(applied, Err(PatchError::Damaged))),
            true => assert!(matches!(applied, Err(PatchError::TooLarge))),
        }
    }
}

#[test]
fn a_patch_cut_anywhere_within_a_window_is_damaged() {
    let one = patch(&[0], &[EXAMPLE_WINDOW]);
    let two = patch(&[0], &[EXAMPLE_WINDOW, EXAMPLE_WINDOW]);
    for (at, outcome) in truncated(&two, GAME) {
        let expected = match at {
            0..3 => matches!(outcome, Err(PatchError::UnknownFormat)),
            // Nothing tells that a window is missing after a whole one.
            at if at == one.len() => outcome.is_ok(),
            _ => matches!(outcome, Err(PatchError::Damaged)),
        };
        assert!(expected, "{at}: {outcome:?}");
    }
}

/// Nothing in it says that more was to come.
#[test]
fn a_patch_cut_between_windows_is_not_verified() -> Result<(), PatchError> {
    let half = |start| Window {
        segment: [8, start],
        size: 8,
        sections: [b"", &[24], &[0]],
        result: &GAME[start as usize..][..8],
        ..EXAMPLE_WINDOW
    };
    let whole = apply(&patch(&[0], &[half(0), half(8)]), GAME)?;
    assert_eq!(whole, (GAME.to_vec(), Verified::Yes));
    let cut = apply(&patch(&[0], &[half(0)]), GAME)?;
    assert_eq!(cut, (GAME[..8].to_vec(), Verified::No));
    Ok(())
}

#[test]
fn an_altered_patch_never_gives_another_result() {
    let patch = patch(&[0], &[EXAMPLE_WINDOW]);
    for (at, outcome) in corrupted(&patch, GAME) {
        if let Ok((result, Verified::Yes)) = outcome {
            assert_eq!(result, EXAMPLE, "{at}");
        }
    }
}
