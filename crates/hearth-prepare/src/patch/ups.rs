//! UPS, which holds the exclusive or of the game and of the patched game wherever they
//! differ ([specification](https://gitlab.com/Laikar/ups-rs/-/blob/main/ups_spec.md)).

use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};

use hearth_game_files::interrupt::Interrupt;

use super::sealed::{self, Seal, Sum, Summed, number};
use super::{BLOCK, OUTPUT_LIMIT, PatchError, Verified, copy, next_byte};

pub(super) const MAGIC: &[u8] = b"UPS1";

pub(super) fn apply(
    patch: &mut File,
    game: &mut File,
    output: &mut File,
    interrupt: &Interrupt,
) -> Result<Verified, PatchError> {
    let seal = Seal::check(patch, MAGIC)?;
    let mut blocks = BufReader::new(patch.take(seal.start - MAGIC.len() as u64));
    let original = Sum {
        size: number(&mut blocks)?,
        crc: seal.original,
    };
    let patched = Sum {
        size: number(&mut blocks)?,
        crc: seal.patched,
    };
    if patched.size > OUTPUT_LIMIT {
        return Err(PatchError::TooLarge);
    }
    sealed::fit(game, original, patched, interrupt)?;

    let mut game = BufReader::with_capacity(BLOCK, game);
    let mut output = Summed::new(BufWriter::new(output));
    // When the patched game is the smaller of the two, blocks go on after its end, for the
    // way back.
    let mut left = patched.size;
    while !blocks.fill_buf().map_err(PatchError::Patch)?.is_empty() {
        let same = number(&mut blocks)?.min(left);
        copy_padded(&mut game, &mut output, same, interrupt)?;
        left -= same;
        loop {
            let change = next_byte(&mut blocks)
                .map_err(PatchError::Patch)?
                .ok_or(PatchError::Damaged)?;
            if left > 0 {
                let byte = next_byte(&mut game).map_err(PatchError::Game)?;
                output
                    .write_all(&[byte.unwrap_or(0) ^ change])
                    .map_err(PatchError::Output)?;
                left -= 1;
            }
            if change == 0 {
                break;
            }
        }
    }
    copy_padded(&mut game, &mut output, left, interrupt)?;
    output.flush().map_err(PatchError::Output)?;
    if output.crc() != patched.crc {
        return Err(PatchError::Damaged);
    }
    Ok(Verified::Yes)
}

/// Copies `length` bytes of the game, which counts as followed by zeros.
fn copy_padded(
    game: &mut impl BufRead,
    output: &mut impl Write,
    length: u64,
    interrupt: &Interrupt,
) -> Result<(), PatchError> {
    let copied = copy(&mut game.take(length), output, interrupt)?;
    if copied < length {
        let zeros = io::repeat(0).take(length - copied);
        copy(&mut BufReader::new(zeros), output, interrupt)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::sealed::tests::{push_number, seal};
    use super::super::tests::{apply, corrupted, truncated};
    use super::*;

    /// A patch with `blocks`, each the distance from the last and the bytes that change.
    fn patch(original: &[u8], patched: &[u8], blocks: &[(u64, &[u8])]) -> Vec<u8> {
        let mut patch = MAGIC.to_vec();
        push_number(&mut patch, original.len() as u64);
        push_number(&mut patch, patched.len() as u64);
        for (distance, changes) in blocks {
            push_number(&mut patch, *distance);
            patch.extend(*changes);
            patch.push(0);
        }
        seal(patch, original, patched)
    }

    /// `Hello, world` made `Jello, World`.
    fn hello() -> (Vec<u8>, &'static [u8], &'static [u8]) {
        let (original, patched) = (&b"Hello, world"[..], &b"Jello, World"[..]);
        let blocks: [(u64, &[u8]); 2] = [(0, &[b'H' ^ b'J']), (5, &[b'w' ^ b'W'])];
        (patch(original, patched, &blocks), original, patched)
    }

    #[test]
    fn changes_are_made_where_they_are() -> Result<(), PatchError> {
        let (patch, original, patched) = hello();
        let (result, verified) = apply(&patch, original)?;
        assert_eq!((&result[..], verified), (patched, Verified::Yes));
        Ok(())
    }

    #[test]
    fn a_game_grows_from_zeros_and_shrinks() -> Result<(), PatchError> {
        let grown = b"abcd\0\0xy";
        let blocks: [(u64, &[u8]); 1] = [(6, b"xy")];
        let (result, _) = apply(&patch(b"abcd", grown, &blocks), b"abcd")?;
        assert_eq!(result, grown);

        let blocks: [(u64, &[u8]); 2] = [(1, &[b'b' ^ b'B']), (2, b"ef")];
        let (result, _) = apply(&patch(b"abcdef", b"aBc", &blocks), b"abcdef")?;
        assert_eq!(result, b"aBc");
        Ok(())
    }

    #[test]
    fn another_game_is_refused_and_so_is_a_patched_one() {
        let (patch, original, patched) = hello();
        assert!(matches!(
            apply(&patch, patched),
            Err(PatchError::AlreadyPatched)
        ));
        for game in [&b""[..], b"Hello, World", b"Hello, world!"] {
            assert!(matches!(apply(&patch, game), Err(PatchError::WrongGame)));
        }
        assert!(apply(&patch, original).is_ok());
    }

    #[test]
    fn the_header_of_a_copier_is_left_out() -> Result<(), PatchError> {
        let (patch, original, patched) = hello();
        let headed = [&[7; 512], original].concat();
        assert_eq!(apply(&patch, &headed)?.0, patched);
        let other = [&[7; 512], &b"Hello, World"[..]].concat();
        assert!(matches!(apply(&patch, &other), Err(PatchError::WrongGame)));
        Ok(())
    }

    #[test]
    fn a_result_that_does_not_match_its_checksum_is_damaged() {
        let blocks: [(u64, &[u8]); 1] = [(0, b"x")];
        let patch = patch(b"abcd", b"abcD", &blocks);
        assert!(matches!(apply(&patch, b"abcd"), Err(PatchError::Damaged)));
    }

    #[test]
    fn a_huge_size_or_distance_writes_nothing_more() -> Result<(), PatchError> {
        let mut huge = MAGIC.to_vec();
        push_number(&mut huge, 4);
        push_number(&mut huge, u64::MAX);
        assert!(matches!(
            apply(&seal(huge, b"abcd", b""), b"abcd"),
            Err(PatchError::TooLarge)
        ));
        let blocks: [(u64, &[u8]); 2] = [(u64::MAX, b"x"), (u64::MAX, b"y")];
        let (result, _) = apply(&patch(b"abcd", b"abcd", &blocks), b"abcd")?;
        assert_eq!(result, b"abcd");
        Ok(())
    }

    #[test]
    fn a_patch_cut_or_altered_anywhere_is_refused() {
        let (patch, original, _) = hello();
        for (at, outcome) in truncated(&patch, original).chain(corrupted(&patch, original)) {
            let expected = match at {
                0..4 => matches!(
                    outcome,
                    Err(PatchError::UnknownFormat | PatchError::Damaged)
                ),
                _ => matches!(outcome, Err(PatchError::Damaged)),
            };
            assert!(expected, "{at}: {outcome:?}");
        }
    }

    #[test]
    fn a_sealed_patch_of_nonsense_is_never_a_panic() {
        let (patch, original, patched) = hello();
        let body = &patch[..patch.len() - 12];
        for at in 4..body.len() {
            for byte in 0..=255 {
                let mut body = body.to_vec();
                body[at] = byte;
                let _ = apply(&seal(body, original, patched), original);
            }
        }
    }
}
