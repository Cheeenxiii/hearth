//! IPS, a list of bytes to write at offsets of up to 24 bits
//! ([description](https://zerosoft.zophar.net/ips.php)). It has no checksum, and nothing in
//! it says which game it is for.

use std::fs::File;
use std::io::{Read, Write};

use super::{PatchError, Verified, copy, read_patch, take, take_array};

pub(super) const MAGIC: &[u8] = b"PATCH";

/// Ends the records. It is also an offset, near 4.5 MB.
const END: [u8; 3] = *b"EOF";

/// The bytes of a game that a record can reach: the largest offset, and the most it writes.
const REACH: u64 = 0xff_ffff + 0xffff;

pub(super) fn apply(
    patch: &mut File,
    game: &mut File,
    output: &mut File,
) -> Result<Verified, PatchError> {
    let patch = read_patch(patch)?;
    let mut records = &patch[..];
    take(&mut records, MAGIC.len())?;
    let mut start = Vec::new();
    game.take(REACH)
        .read_to_end(&mut start)
        .map_err(PatchError::Game)?;
    let cut = change(&mut start, records)?;
    if let Some(size) = cut {
        start.truncate(size);
    }
    output.write_all(&start).map_err(PatchError::Output)?;
    if cut.is_none() {
        copy(game, output)?;
    }
    Ok(Verified::No)
}

/// Makes the changes of `records` in the start of a game, and gives the size to cut the game
/// to, an extension of Lunar IPS.
fn change(start: &mut Vec<u8>, mut records: &[u8]) -> Result<Option<usize>, PatchError> {
    loop {
        let offset = take_array(&mut records)?;
        // After the offset of a record come 6 bytes at least: its size, a byte and the end.
        if offset == END {
            match *records {
                [] => return Ok(None),
                [a, b, c] => return Ok(Some(integer([a, b, c]))),
                _ => {}
            }
        }
        let offset = integer(offset);
        let size = integer(take_array::<2>(&mut records)?);
        if size == 0 {
            let run = integer(take_array::<2>(&mut records)?);
            let [byte] = take_array(&mut records)?;
            if run == 0 {
                return Err(PatchError::Damaged);
            }
            space(start, offset, run).fill(byte);
        } else {
            let bytes = take(&mut records, size)?;
            space(start, offset, size).copy_from_slice(bytes);
        }
    }
}

/// The `size` bytes at `offset`, after zeros if the game ends before.
fn space(start: &mut Vec<u8>, offset: usize, size: usize) -> &mut [u8] {
    let end = offset + size;
    if start.len() < end {
        start.resize(end, 0);
    }
    &mut start[offset..end]
}

/// An integer of an IPS patch, of 2 or 3 bytes.
fn integer<const N: usize>(bytes: [u8; N]) -> usize {
    bytes
        .iter()
        .fold(0, |value, &byte| value << 8 | usize::from(byte))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{apply, corrupted, truncated};
    use super::*;

    fn patch(parts: &[&[u8]]) -> Vec<u8> {
        [MAGIC, &parts.concat()].concat()
    }

    #[test]
    fn records_and_runs_are_written_in_order() -> Result<(), PatchError> {
        let patch = patch(&[
            b"\0\0\x01\0\x02XY",
            b"\0\0\x02\0\0\0\x03z",
            b"\0\0\x07\0\x01!",
            b"EOF",
        ]);
        let (result, verified) = apply(&patch, b"abcdef")?;
        assert_eq!(result, b"aXzzzf\0!");
        assert_eq!(verified, Verified::No);
        Ok(())
    }

    #[test]
    fn a_game_is_cut_to_the_size_after_the_end() -> Result<(), PatchError> {
        let game = vec![1; REACH as usize + 10];
        let cut = |size: &[u8]| {
            let patch = patch(&[b"\0\0\0\0\x01xEOF", size]);
            apply(&patch, &game).map(|(result, _)| result)
        };
        assert_eq!(cut(b"\0\0\x03")?, b"x\x01\x01");
        assert_eq!(cut(b"\xff\xff\xff")?.len(), 0xff_ffff);
        assert_eq!(cut(b"")?.len(), game.len());
        let short = apply(&patch(&[b"EOF\0\0\x09"]), b"abc")?.0;
        assert_eq!(short, b"abc");
        Ok(())
    }

    #[test]
    fn a_record_may_be_at_the_offset_that_reads_eof() -> Result<(), PatchError> {
        let at = 0x45_4f46;
        for record in [&b"EOF\0\x01x"[..], b"EOF\0\0\0\x01x"] {
            let patch = patch(&[record, b"EOF"]);
            let (result, _) = apply(&patch, b"abc")?;
            assert_eq!(result.len(), at + 1);
            assert_eq!(result[at], b'x');
        }
        Ok(())
    }

    #[test]
    fn the_last_byte_in_reach_is_followed_by_the_rest_of_the_game() -> Result<(), PatchError> {
        let mut game = vec![1; REACH as usize];
        game.extend(b"end");
        let patch = patch(&[b"\xff\xff\xff\0\0\xff\xffx", b"EOF"]);
        let (result, _) = apply(&patch, &game)?;
        assert_eq!(result[REACH as usize - 1..], *b"xend");
        assert_eq!(result.len(), game.len());
        Ok(())
    }

    #[test]
    fn a_patch_cut_anywhere_is_damaged() {
        let patch = patch(&[b"\0\0\x01\0\x02XY", b"\0\0\x02\0\0\0\x03z", b"EOF"]);
        for (at, outcome) in truncated(&patch, b"abcdef") {
            let expected = match at {
                0..5 => matches!(outcome, Err(PatchError::UnknownFormat)),
                _ => matches!(outcome, Err(PatchError::Damaged)),
            };
            assert!(expected, "{at}: {outcome:?}");
        }
    }

    #[test]
    fn what_follows_the_end_or_an_empty_run_is_damaged() {
        for records in [&b"EOFx"[..], b"EOFxxxx", b"\0\0\0\0\0\0\0xEOF"] {
            let applied = apply(&patch(&[records]), b"abc");
            assert!(matches!(applied, Err(PatchError::Damaged)));
        }
    }

    #[test]
    fn an_altered_patch_is_never_a_panic() {
        let patch = patch(&[b"\0\0\x01\0\x02XY\0\0\x02\0\0\0\x03zEOF\0\0\x04"]);
        assert!(corrupted(&patch, b"abcdef").any(|(_, outcome)| outcome.is_ok()));
    }
}
