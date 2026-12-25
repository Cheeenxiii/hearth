//! BPS, which builds the patched game from pieces of the game, of itself and of the patch
//! ([specification](https://github.com/Alcaro/Flips/blob/master/bps_spec.md)).
//!
//! The pieces come from anywhere, so the game and the result are held in memory.

use std::fs::File;
use std::io::{Read, Write};

use hearth_game_files::interrupt::Interrupt;

use super::sealed::{self, Seal, Sum, number};
use super::{MEMORY_LIMIT, PatchError, Verified, copy_within, go_on, take};

pub(super) const MAGIC: &[u8] = b"BPS1";

pub(super) fn apply(
    patch: &mut File,
    game: &mut File,
    output: &mut File,
    interrupt: &Interrupt,
) -> Result<Verified, PatchError> {
    let seal = Seal::check(patch, MAGIC)?;
    if seal.start > MEMORY_LIMIT {
        return Err(PatchError::TooLarge);
    }
    let mut body = Vec::new();
    patch
        .take(seal.start - MAGIC.len() as u64)
        .read_to_end(&mut body)
        .map_err(PatchError::Patch)?;
    let mut actions = &body[..];
    let original = Sum {
        size: number(&mut actions)?,
        crc: seal.original,
    };
    let patched = Sum {
        size: number(&mut actions)?,
        crc: seal.patched,
    };
    if original.size.max(patched.size) > MEMORY_LIMIT {
        return Err(PatchError::TooLarge);
    }
    let metadata = to_usize(number(&mut actions)?)?;
    take(&mut actions, metadata)?;
    sealed::fit(game, original, patched, interrupt)?;

    let mut source = Vec::new();
    game.take(original.size)
        .read_to_end(&mut source)
        .map_err(PatchError::Game)?;
    let target = build(actions, &source, to_usize(patched.size)?, interrupt)?;
    if crc32fast::hash(&target) != patched.crc {
        return Err(PatchError::Damaged);
    }
    output.write_all(&target).map_err(PatchError::Output)?;
    Ok(Verified::Yes)
}

/// The `size` bytes that `actions` make.
fn build(
    mut actions: &[u8],
    source: &[u8],
    size: usize,
    interrupt: &Interrupt,
) -> Result<Vec<u8>, PatchError> {
    let mut target = Vec::new();
    target
        .try_reserve_exact(size)
        .map_err(|error| PatchError::Output(error.into()))?;
    let (mut source_at, mut target_at) = (0, 0);
    while !actions.is_empty() {
        go_on(interrupt)?;
        let action = number(&mut actions)?;
        let length = to_usize(action >> 2)? + 1;
        if length > size - target.len() {
            return Err(PatchError::Damaged);
        }
        match action & 3 {
            0 => target.extend_from_slice(piece(source, target.len(), length)?),
            1 => target.extend_from_slice(take(&mut actions, length)?),
            2 => {
                source_at = moved(source_at, number(&mut actions)?)?;
                target.extend_from_slice(piece(source, source_at, length)?);
                source_at += length;
            }
            _ => {
                target_at = moved(target_at, number(&mut actions)?)?;
                if target_at >= target.len() {
                    return Err(PatchError::Damaged);
                }
                copy_within(&mut target, target_at, length);
                target_at += length;
            }
        }
    }
    if target.len() != size {
        return Err(PatchError::Damaged);
    }
    Ok(target)
}

fn piece(source: &[u8], start: usize, length: usize) -> Result<&[u8], PatchError> {
    start
        .checked_add(length)
        .and_then(|end| source.get(start..end))
        .ok_or(PatchError::Damaged)
}

/// Where a copy starts: `at` moved by `by`, whose lowest bit is its sign.
fn moved(at: usize, by: u64) -> Result<usize, PatchError> {
    let distance = to_usize(by >> 1)?;
    let start = if by & 1 == 0 {
        at.checked_add(distance)
    } else {
        at.checked_sub(distance)
    };
    start.ok_or(PatchError::Damaged)
}

fn to_usize(value: u64) -> Result<usize, PatchError> {
    usize::try_from(value).map_err(|_| PatchError::Damaged)
}

#[cfg(test)]
mod tests {
    use super::super::sealed::tests::{push_number, seal};
    use super::super::tests::{apply, corrupted, truncated};
    use super::*;

    enum Action<'a> {
        SourceRead(u64),
        TargetRead(&'a [u8]),
        SourceCopy(u64, i64),
        TargetCopy(u64, i64),
    }
    use Action::*;

    fn body(original: u64, patched: u64, metadata: &[u8], actions: &[Action]) -> Vec<u8> {
        let mut patch = MAGIC.to_vec();
        for size in [original, patched, metadata.len() as u64] {
            push_number(&mut patch, size);
        }
        patch.extend(metadata);
        for action in actions {
            let (code, length, distance) = match *action {
                SourceRead(length) => (0, length, None),
                TargetRead(bytes) => (1, bytes.len() as u64, None),
                SourceCopy(length, distance) => (2, length, Some(distance)),
                TargetCopy(length, distance) => (3, length, Some(distance)),
            };
            push_number(&mut patch, (length - 1) << 2 | code);
            if let TargetRead(bytes) = action {
                patch.extend(*bytes);
            }
            if let Some(distance) = distance {
                let sign = u64::from(distance < 0);
                push_number(&mut patch, distance.unsigned_abs() << 1 | sign);
            }
        }
        patch
    }

    const ORIGINAL: &[u8] = b"The quick brown fox";
    const PATCHED: &[u8] = b"The brown quick ha ha ha ha fox";

    /// A patch with every action, and copies that go forward, back and over themselves.
    fn fox() -> Vec<u8> {
        let actions = [
            SourceRead(4),
            SourceCopy(6, 10),
            SourceCopy(6, -12),
            TargetRead(b"ha "),
            TargetCopy(9, 16),
            SourceCopy(3, 6),
        ];
        let size = |bytes: &[u8]| bytes.len() as u64;
        let body = body(size(ORIGINAL), size(PATCHED), b"<note/>", &actions);
        seal(body, ORIGINAL, PATCHED)
    }

    #[test]
    fn a_game_is_built_from_pieces() -> Result<(), PatchError> {
        let (result, verified) = apply(&fox(), ORIGINAL)?;
        assert_eq!(result, PATCHED);
        assert_eq!(verified, Verified::Yes);
        Ok(())
    }

    #[test]
    fn another_game_is_refused_and_so_is_a_patched_one() {
        assert!(matches!(
            apply(&fox(), PATCHED),
            Err(PatchError::AlreadyPatched)
        ));
        for game in [&b""[..], b"The quick brown cat"] {
            assert!(matches!(apply(&fox(), game), Err(PatchError::WrongGame)));
        }
    }

    #[test]
    fn the_header_of_a_copier_is_left_out() -> Result<(), PatchError> {
        let headed = [&[0; 512], ORIGINAL].concat();
        assert_eq!(apply(&fox(), &headed)?.0, PATCHED);
        Ok(())
    }

    #[test]
    fn a_piece_from_outside_is_damaged() {
        for actions in [
            &[SourceRead(5)][..],
            &[SourceCopy(4, 1)],
            &[SourceCopy(1, -1)],
            &[SourceCopy(1, i64::MAX)],
            &[SourceCopy(2, 2), SourceCopy(1, i64::MAX)],
            &[TargetCopy(4, 0)],
            &[SourceRead(1), TargetCopy(3, 1)],
            &[SourceRead(1), TargetCopy(3, -1)],
            &[SourceRead(3)],
            &[SourceRead(4), TargetRead(b"x")],
            &[SourceCopy(1 << 62, 0)],
        ] {
            let patch = seal(body(4, 4, b"", actions), b"abcd", b"abcd");
            assert!(matches!(apply(&patch, b"abcd"), Err(PatchError::Damaged)));
        }
    }

    #[test]
    fn a_size_over_the_limit_is_refused() {
        for (original, patched) in [(4, MEMORY_LIMIT + 1), (u64::MAX, 4)] {
            let patch = seal(body(original, patched, b"", &[]), b"abcd", b"");
            assert!(matches!(apply(&patch, b"abcd"), Err(PatchError::TooLarge)));
        }
    }

    #[test]
    fn a_patch_cut_or_altered_anywhere_is_refused() {
        let patch = fox();
        for (at, outcome) in truncated(&patch, ORIGINAL).chain(corrupted(&patch, ORIGINAL)) {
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
        let patch = fox();
        let body = &patch[..patch.len() - 12];
        for at in 4..body.len() {
            for byte in 0..=255 {
                let mut body = body.to_vec();
                body[at] = byte;
                let _ = apply(&seal(body, ORIGINAL, PATCHED), ORIGINAL);
            }
        }
    }
}
