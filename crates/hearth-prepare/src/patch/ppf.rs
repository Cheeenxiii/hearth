//! PPF, the format of patches for PlayStation discs, in its three versions
//! ([specification of the third, and source of its author's tools for all
//! three](https://github.com/meunierd/ppf)). It has no checksum. Most patches hold a few
//! sectors of the disc they are for.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};

use hearth_game_files::interrupt::Interrupt;

use super::{BLOCK, PatchError, Verified, copy, read_patch, take, take_array};

pub(super) const MAGIC_1: &[u8] = b"PPF1";
pub(super) const MAGIC_2: &[u8] = b"PPF2";
pub(super) const MAGIC_3: &[u8] = b"PPF3";

/// The magic, the method and the description, which start every version.
const COMMON: usize = 56;

/// Follows the changes when the patch comes with a text about itself.
const FILE_ID: &[u8] = b"@BEGIN_FILE_ID.DIZ";

/// The bytes of the disc that a patch may hold: the start of its volume descriptor, as a CD
/// image stores it, and the same in a disc image of PrimoDVD.
const SAMPLE: usize = 1024;
const SAMPLE_AT: u64 = 0x9320;
const SAMPLE_AT_IN_GI: u64 = 0x80a0;

/// What the header of a patch says of the rest.
#[derive(Clone, Copy)]
struct Layout {
    has_wide_offsets: bool,
    /// The bytes that a change replaced follow it.
    has_undo: bool,
}

pub(super) fn apply(
    patch: &mut File,
    game: &mut File,
    output: &mut File,
    interrupt: &Interrupt,
) -> Result<Verified, PatchError> {
    let patch = read_patch(patch)?;
    let mut rest = &patch[..];
    let common = take(&mut rest, COMMON)?;
    let layout = if common.starts_with(MAGIC_1) {
        Layout {
            has_wide_offsets: false,
            has_undo: false,
        }
    } else if common.starts_with(MAGIC_2) {
        // The size of the disc. Version 3 dropped it, as it refused discs that were right.
        take(&mut rest, 4)?;
        check_sample(game, SAMPLE_AT, take(&mut rest, SAMPLE)?)?;
        Layout {
            has_wide_offsets: false,
            has_undo: false,
        }
    } else {
        let [image, has_sample, has_undo, _] = take_array(&mut rest)?;
        if has_sample != 0 {
            let at = match image {
                0 => SAMPLE_AT,
                _ => SAMPLE_AT_IN_GI,
            };
            check_sample(game, at, take(&mut rest, SAMPLE)?)?;
        }
        Layout {
            has_wide_offsets: true,
            has_undo: has_undo != 0,
        }
    };
    game.rewind().map_err(PatchError::Game)?;
    let size = copy(
        &mut BufReader::with_capacity(BLOCK, game),
        output,
        interrupt,
    )?;
    change(output, size, rest, layout)?;
    Ok(Verified::No)
}

fn check_sample(game: &mut File, at: u64, sample: &[u8]) -> Result<(), PatchError> {
    let mut found = [0; SAMPLE];
    game.seek(SeekFrom::Start(at))
        .and_then(|_| game.read_exact(&mut found))
        .map_err(|error| match error.kind() {
            io::ErrorKind::UnexpectedEof => PatchError::WrongGame,
            _ => PatchError::Game(error),
        })?;
    if found != sample {
        return Err(PatchError::WrongGame);
    }
    Ok(())
}

/// Makes `changes` in `disc`, of `size` bytes.
fn change(
    disc: &mut File,
    mut size: u64,
    mut changes: &[u8],
    layout: Layout,
) -> Result<(), PatchError> {
    if changes.is_empty() {
        return Err(PatchError::Damaged);
    }
    while !changes.is_empty() && !changes.starts_with(FILE_ID) {
        let offset = if layout.has_wide_offsets {
            u64::from_le_bytes(take_array(&mut changes)?)
        } else {
            u32::from_le_bytes(take_array(&mut changes)?).into()
        };
        let [length] = take_array(&mut changes)?;
        let bytes = take(&mut changes, length.into())?;
        if layout.has_undo {
            take(&mut changes, length.into())?;
        }
        // A disc may grow, but not by a hole: the patch is for one that is larger.
        if offset > size {
            return Err(PatchError::WrongGame);
        }
        disc.seek(SeekFrom::Start(offset))
            .and_then(|_| disc.write_all(bytes))
            .map_err(PatchError::Output)?;
        size = size.max(offset + u64::from(length));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::{apply, corrupted, truncated};
    use super::*;

    fn disc() -> Vec<u8> {
        (0..40_000_u32).map(|at| (at / 7) as u8).collect()
    }

    fn header(magic: &[u8]) -> Vec<u8> {
        let mut header = magic.to_vec();
        header.resize(COMMON, b' ');
        header
    }

    fn sample(disc: &[u8], at: u64) -> &[u8] {
        &disc[at as usize..][..SAMPLE]
    }

    /// A patch of version 3 with one change of 2 bytes at 300.
    fn third(options: [u8; 4], sample: &[u8], undo: &[u8]) -> Vec<u8> {
        let mut patch = header(b"PPF30\x02");
        patch.extend(options);
        patch.extend(sample);
        patch.extend(b"\x2c\x01\0\0\0\0\0\0\x02XY");
        patch.extend(undo);
        patch
    }

    fn changed(at: usize, bytes: &[u8]) -> Vec<u8> {
        let mut disc = disc();
        disc[at..at + bytes.len()].copy_from_slice(bytes);
        disc
    }

    #[test]
    fn the_first_version_is_a_list_of_changes() -> Result<(), PatchError> {
        let mut patch = header(b"PPF10\0");
        patch.extend(b"\x01\0\0\0\x01A\x02\x01\0\0\x02BC");
        let (result, verified) = apply(&patch, &disc())?;
        let mut expected = changed(1, b"A");
        expected[258..260].copy_from_slice(b"BC");
        assert_eq!(result, expected);
        assert_eq!(verified, Verified::No);
        Ok(())
    }

    #[test]
    fn the_second_version_knows_its_disc_whatever_its_size() -> Result<(), PatchError> {
        let mut patch = header(b"PPF20\x01");
        patch.extend(1_u32.to_le_bytes());
        patch.extend(sample(&disc(), SAMPLE_AT));
        patch.extend(b"\x2c\x01\0\0\x02XY");
        patch.extend(b"@BEGIN_FILE_ID.DIZtext@END_FILE_ID.DIZ\x04\0\0\0");
        assert_eq!(apply(&patch, &disc())?.0, changed(300, b"XY"));
        let other = changed(SAMPLE_AT as usize + 1000, b"other");
        assert!(matches!(apply(&patch, &other), Err(PatchError::WrongGame)));
        assert!(matches!(
            apply(&patch, &disc()[..38_000]),
            Err(PatchError::WrongGame)
        ));
        Ok(())
    }

    #[test]
    fn the_third_version_may_hold_a_sample_and_what_it_replaces() -> Result<(), PatchError> {
        let disc = disc();
        let expected = changed(300, b"XY");
        let undo = &disc[300..302];
        for patch in [
            third([0, 0, 0, 0], b"", b""),
            third([0, 0, 1, 0], b"", undo),
            third([0, 1, 1, 0], sample(&disc, SAMPLE_AT), undo),
            third([1, 1, 0, 0], sample(&disc, SAMPLE_AT_IN_GI), b""),
            [
                third([0; 4], b"", b""),
                b"@BEGIN_FILE_ID.DIZtext@END_FILE_ID.DIZ\x04\0".to_vec(),
            ]
            .concat(),
        ] {
            assert_eq!(apply(&patch, &disc)?.0, expected);
        }
        let patch = third([1, 1, 0, 0], sample(&disc, SAMPLE_AT), b"");
        assert!(matches!(apply(&patch, &disc), Err(PatchError::WrongGame)));
        Ok(())
    }

    #[test]
    fn a_disc_grows_from_its_end_only() -> Result<(), PatchError> {
        let at = |offset: u64| {
            let mut patch = header(b"PPF30\x02");
            patch.extend([0; 4]);
            patch.extend(offset.to_le_bytes());
            patch.extend(b"\x02XY");
            apply(&patch, b"abcd")
        };
        assert_eq!(at(3)?.0, b"abcXY");
        assert_eq!(at(4)?.0, b"abcdXY");
        for offset in [5, u64::MAX] {
            assert!(matches!(at(offset), Err(PatchError::WrongGame)));
        }
        Ok(())
    }

    #[test]
    fn a_patch_cut_before_its_first_change_ends_is_damaged() {
        let patch = third([0, 0, 1, 0], b"", b"ab");
        for (at, outcome) in truncated(&patch, &disc()) {
            let expected = match at {
                0..4 => matches!(outcome, Err(PatchError::UnknownFormat)),
                _ => matches!(outcome, Err(PatchError::Damaged)),
            };
            assert!(expected, "{at}: {outcome:?}");
        }
    }

    #[test]
    fn an_altered_patch_is_never_a_panic() {
        let patch = third([0, 0, 1, 0], b"", b"ab");
        assert!(corrupted(&patch, &disc()).any(|(_, outcome)| outcome.is_ok()));
    }
}
