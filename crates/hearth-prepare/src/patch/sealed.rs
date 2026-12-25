//! What UPS and BPS, by the same author, have in common: their integers, and the CRC-32s of
//! the game, of the patched game and of the patch itself in their last 12 bytes.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};

use hearth_game_files::interrupt::Interrupt;

use super::{BLOCK, PatchError, copy, from_patch, next_byte, size};

/// The checksums at the end of a patch.
const FOOTER: u64 = 12;

/// The bytes that copiers of cartridges put before the game, in `.smc` files for example.
/// They say nothing that an emulator needs.
pub(super) const COPIER_HEADER: u64 = 512;

/// A file as a patch describes it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Sum {
    pub size: u64,
    pub crc: u32,
}

/// The end of a patch whose own checksum is right.
pub(super) struct Seal {
    /// The CRC-32 of the game.
    pub original: u32,
    /// The CRC-32 of the patched game.
    pub patched: u32,
    /// Where the checksums start, and so where the changes end.
    pub start: u64,
}

impl Seal {
    /// Reads the end of `patch`, which starts with `magic`, and checks all of it. `patch` is
    /// left after its magic.
    pub fn check(patch: &mut File, magic: &[u8]) -> Result<Self, PatchError> {
        let magic = magic.len() as u64;
        let size = size(patch).map_err(PatchError::Patch)?;
        let start = size
            .checked_sub(FOOTER)
            .filter(|&start| start >= magic)
            .ok_or(PatchError::Damaged)?;
        let mut sum = Summed::new(io::sink());
        io::copy(&mut patch.take(size - 4), &mut sum).map_err(PatchError::Patch)?;
        patch
            .seek(SeekFrom::Start(start))
            .map_err(PatchError::Patch)?;
        let [original, patched, whole] = [read_crc(patch)?, read_crc(patch)?, read_crc(patch)?];
        if sum.crc() != whole {
            return Err(PatchError::Damaged);
        }
        patch
            .seek(SeekFrom::Start(magic))
            .map_err(PatchError::Patch)?;
        Ok(Self {
            original,
            patched,
            start,
        })
    }
}

fn read_crc(patch: &mut File) -> Result<u32, PatchError> {
    let mut crc = [0; 4];
    patch.read_exact(&mut crc).map_err(from_patch)?;
    Ok(u32::from_le_bytes(crc))
}

/// Leaves `game` at the start of what is `original`: that of the file, or the end of the
/// header of a copier, which the patched game is then written without.
///
/// UPS patches also undo themselves, and turn a patched game back into the original. To the
/// player who applies a translation, a result without it would be a fault, so a game that is
/// already `patched` is refused as such.
pub(super) fn fit(
    game: &mut File,
    original: Sum,
    patched: Sum,
    interrupt: &Interrupt,
) -> Result<(), PatchError> {
    let size = size(game).map_err(PatchError::Game)?;
    let mut is_patched = false;
    for start in [0, COPIER_HEADER] {
        let Some(size) = size.checked_sub(start) else {
            continue;
        };
        if size != original.size && size != patched.size {
            continue;
        }
        let crc = crc_from(game, start, interrupt)?;
        let game_sum = Sum { size, crc };
        if game_sum == original {
            game.seek(SeekFrom::Start(start))
                .map_err(PatchError::Game)?;
            return Ok(());
        }
        is_patched |= game_sum == patched;
    }
    Err(if is_patched {
        PatchError::AlreadyPatched
    } else {
        PatchError::WrongGame
    })
}

fn crc_from(game: &mut File, start: u64, interrupt: &Interrupt) -> Result<u32, PatchError> {
    game.seek(SeekFrom::Start(start))
        .map_err(PatchError::Game)?;
    let mut sum = Summed::new(io::sink());
    copy(
        &mut BufReader::with_capacity(BLOCK, game),
        &mut sum,
        interrupt,
    )?;
    Ok(sum.crc())
}

/// An integer of either format: seven bits a byte, the lowest first, the last byte marked.
/// Each further byte adds one to what it stands for, so that no value has two encodings.
pub(super) fn number(patch: &mut impl BufRead) -> Result<u64, PatchError> {
    let mut value = 0_u64;
    let mut unit = 1_u64;
    loop {
        let byte = next_byte(patch)
            .map_err(PatchError::Patch)?
            .ok_or(PatchError::Damaged)?;
        value = u64::from(byte & 0x7f)
            .checked_mul(unit)
            .and_then(|part| value.checked_add(part))
            .ok_or(PatchError::Damaged)?;
        if byte & 0x80 != 0 {
            return Ok(value);
        }
        unit = unit.checked_mul(0x80).ok_or(PatchError::Damaged)?;
        value = value.checked_add(unit).ok_or(PatchError::Damaged)?;
    }
}

/// A writer that keeps the CRC-32 of what goes through it.
pub(super) struct Summed<W> {
    inner: W,
    hasher: crc32fast::Hasher,
}

impl<W> Summed<W> {
    pub fn new(inner: W) -> Self {
        Self {
            inner,
            hasher: crc32fast::Hasher::new(),
        }
    }

    pub fn crc(self) -> u32 {
        self.hasher.finalize()
    }
}

impl<W: Write> Write for Summed<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(bytes)?;
        self.hasher.update(&bytes[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Appends `value` to `patch`, as the specification of BPS encodes it.
    pub(in crate::patch) fn push_number(patch: &mut Vec<u8>, mut value: u64) {
        loop {
            let low = (value & 0x7f) as u8;
            value >>= 7;
            if value == 0 {
                patch.push(low | 0x80);
                return;
            }
            patch.push(low);
            value -= 1;
        }
    }

    /// Ends `patch` with its checksums.
    pub(in crate::patch) fn seal(mut patch: Vec<u8>, original: &[u8], patched: &[u8]) -> Vec<u8> {
        for bytes in [original, patched] {
            patch.extend(crc32fast::hash(bytes).to_le_bytes());
        }
        let whole = crc32fast::hash(&patch);
        patch.extend(whole.to_le_bytes());
        patch
    }

    #[test]
    fn an_integer_has_one_encoding() -> Result<(), PatchError> {
        for (value, bytes) in [
            (0, &[0x80][..]),
            (127, &[0xff]),
            (128, &[0x00, 0x80]),
            (129, &[0x01, 0x80]),
            (16_511, &[0x7f, 0xff]),
            (16_512, &[0x00, 0x00, 0x80]),
        ] {
            let mut encoded = Vec::new();
            push_number(&mut encoded, value);
            assert_eq!(encoded, bytes);
            assert_eq!(number(&mut &bytes[..])?, value);
        }
        let mut largest = Vec::new();
        push_number(&mut largest, u64::MAX);
        assert_eq!(number(&mut &largest[..])?, u64::MAX);
        Ok(())
    }

    #[test]
    fn an_integer_that_does_not_end_or_fit_is_damaged() {
        for bytes in [&[][..], &[0x00], &[0x7f; 9], &[0x7f; 40], &[0x00; 40]] {
            assert!(matches!(number(&mut &bytes[..]), Err(PatchError::Damaged)));
        }
        let mut over = Vec::new();
        push_number(&mut over, u64::MAX);
        if let Some(last) = over.last_mut() {
            *last += 1;
        }
        assert!(matches!(number(&mut &over[..]), Err(PatchError::Damaged)));
    }
}
