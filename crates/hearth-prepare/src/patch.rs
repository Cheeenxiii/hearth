//! Applying a patch, a fan translation for example, to the player's own game
//! ([#272](https://github.com/hearth-console/hearth/issues/272)).
//!
//! Both files come from the player. Everything a patch declares is checked before it is
//! used: its lengths and offsets may be damaged, or made to harm.

mod bps;
mod ips;
mod ppf;
mod sealed;
mod ups;
mod vcdiff;

use std::fs::File;
use std::io::{self, BufRead, Read, Seek, SeekFrom, Write};
use std::path::Path;

use hearth_game_files::interrupt::Interrupt;

/// Largest patched game written, in bytes: more than a dual-layer DVD holds. A patch of a
/// few bytes can declare any size.
const OUTPUT_LIMIT: u64 = 16 << 30;

/// Largest file or result held in memory, in bytes, by the formats that need it.
const MEMORY_LIMIT: u64 = 1 << 30;

/// How much of a file is copied at once.
const BLOCK: usize = 128 * 1024;

/// Why a patch was not applied. Each variant is one thing the player is told.
#[derive(Debug, thiserror::Error)]
pub enum PatchError {
    #[error("stopped")]
    Stopped,
    #[error("the patch is of no known format: if it is an archive, extract the patch from it")]
    UnknownFormat,
    /// Truncated, altered, or wrong since it was made.
    #[error("the patch is damaged")]
    Damaged,
    #[error("the patch is for another game, or another version of it")]
    WrongGame,
    #[error("the game already has this patch")]
    AlreadyPatched,
    /// The patch is sound, and another tool applies it.
    #[error("the patch is compressed with {0}, which is not supported")]
    UnsupportedCompression(&'static str),
    /// The same, for any other part of its format.
    #[error("the patch uses a part of its format that is not supported")]
    Unsupported,
    /// The patch, the game or the result is over what this format is applied to.
    #[error("the patch or the game is too large")]
    TooLarge,
    #[error("the patch cannot be read")]
    Patch(#[source] io::Error),
    #[error("the game cannot be read")]
    Game(#[source] io::Error),
    #[error("the patched game cannot be written")]
    Output(#[source] io::Error),
}

/// Whether the result is known to be the game that the author of the patch made.
#[must_use]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verified {
    /// All of it matches the checksums of the patch.
    Yes,
    /// The patch has no checksum of the result, or may lack its end. Only the player can
    /// find out that it went on the wrong game.
    No,
    /// The same, and the game starts with the header of a copier, which the patch may not
    /// count: it is then applied 512 bytes too early.
    MayBeShifted,
}

/// The format of a patch, which its first bytes tell.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Ips,
    Ups,
    Bps,
    /// What xdelta3 writes, in files named `.xdelta`, `.vcdiff` or `.delta`.
    Vcdiff,
    /// The format of patches for PlayStation discs.
    Ppf,
}

impl Format {
    fn of(start: &[u8]) -> Option<Self> {
        const MAGICS: [(&[u8], Format); 7] = [
            (ips::MAGIC, Format::Ips),
            (ups::MAGIC, Format::Ups),
            (bps::MAGIC, Format::Bps),
            (vcdiff::MAGIC, Format::Vcdiff),
            (ppf::MAGIC_1, Format::Ppf),
            (ppf::MAGIC_2, Format::Ppf),
            (ppf::MAGIC_3, Format::Ppf),
        ];
        let known = MAGICS.iter().find(|(magic, _)| start.starts_with(magic));
        known.map(|&(_, format)| format)
    }
}

/// A patch file whose format is known. The rest of it is checked as it is applied.
#[derive(Debug)]
pub struct Patch {
    file: File,
    format: Format,
}

impl Patch {
    pub fn open(path: &Path) -> Result<Self, PatchError> {
        let mut file = File::open(path).map_err(PatchError::Patch)?;
        let mut start = Vec::new();
        let longest = ips::MAGIC.len() as u64;
        (&mut file)
            .take(longest)
            .read_to_end(&mut start)
            .map_err(PatchError::Patch)?;
        let format = Format::of(&start).ok_or(PatchError::UnknownFormat)?;
        Ok(Self { file, format })
    }

    pub fn format(&self) -> Format {
        self.format
    }

    /// Writes the patched game to `output`, a new file open for reading and writing. The
    /// game at `source` is only read.
    ///
    /// After an error, what `output` holds is to be thrown away.
    pub fn apply(
        &mut self,
        source: &Path,
        output: &mut File,
        interrupt: &Interrupt,
    ) -> Result<Verified, PatchError> {
        // Never the player's own file, opened by mistake.
        if size(output).map_err(PatchError::Output)? != 0 {
            let error = io::Error::new(io::ErrorKind::AlreadyExists, "the output is not empty");
            return Err(PatchError::Output(error));
        }
        let mut game = File::open(source).map_err(PatchError::Game)?;
        self.file.rewind().map_err(PatchError::Patch)?;
        let apply = match self.format {
            Format::Ips => ips::apply,
            Format::Ups => ups::apply,
            Format::Bps => bps::apply,
            Format::Vcdiff => vcdiff::apply,
            Format::Ppf => ppf::apply,
        };
        apply(&mut self.file, &mut game, output, interrupt)
    }
}

/// The size of a file, which is left at its start.
fn size(file: &mut File) -> io::Result<u64> {
    let size = file.seek(SeekFrom::End(0))?;
    file.rewind()?;
    Ok(size)
}

/// An error met while reading what the patch says is there.
fn from_patch(error: io::Error) -> PatchError {
    match error.kind() {
        io::ErrorKind::UnexpectedEof => PatchError::Damaged,
        _ => PatchError::Patch(error),
    }
}

/// The whole patch, for the formats whose patches are read in memory.
fn read_patch(patch: &mut File) -> Result<Vec<u8>, PatchError> {
    if size(patch).map_err(PatchError::Patch)? > MEMORY_LIMIT {
        return Err(PatchError::TooLarge);
    }
    let mut bytes = Vec::new();
    patch
        .take(MEMORY_LIMIT)
        .read_to_end(&mut bytes)
        .map_err(PatchError::Patch)?;
    Ok(bytes)
}

/// The next byte, or `None` at the end.
fn next_byte(reader: &mut impl BufRead) -> io::Result<Option<u8>> {
    reader.bytes().next().transpose()
}

/// Takes the first `length` bytes of what is left of a patch.
fn take<'a>(rest: &mut &'a [u8], length: usize) -> Result<&'a [u8], PatchError> {
    rest.split_off(..length).ok_or(PatchError::Damaged)
}

/// The same, for a length known in advance.
fn take_array<const N: usize>(rest: &mut &[u8]) -> Result<[u8; N], PatchError> {
    let (array, after) = rest.split_first_chunk().ok_or(PatchError::Damaged)?;
    *rest = after;
    Ok(*array)
}

/// Ends the work once the player stopped it.
fn go_on(interrupt: &Interrupt) -> Result<(), PatchError> {
    if interrupt.get().is_some() {
        return Err(PatchError::Stopped);
    }
    Ok(())
}

/// Copies all of `game`, and gives the number of bytes. Unlike [`io::copy`], it tells a game
/// that cannot be read from a disk that is full.
fn copy(
    game: &mut impl BufRead,
    output: &mut impl Write,
    interrupt: &Interrupt,
) -> Result<u64, PatchError> {
    let mut copied = 0;
    loop {
        go_on(interrupt)?;
        let block = match game.fill_buf() {
            Ok([]) => return Ok(copied),
            Ok(block) => block,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(PatchError::Game(error)),
        };
        output.write_all(block).map_err(PatchError::Output)?;
        let length = block.len();
        game.consume(length);
        copied += length as u64;
    }
}

/// Appends `length` bytes of `target` to itself, from `start`, which it holds. Those
/// appended count as well, so a few bytes can repeat.
fn copy_within(target: &mut Vec<u8>, start: usize, mut length: usize) {
    while length > 0 {
        let part = length.min(target.len() - start);
        target.extend_from_within(start..start + part);
        length -= part;
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    pub(super) type Outcome = Result<(Vec<u8>, Verified), PatchError>;

    /// Applies `patch` to `game` as the tool does, from file to file. An error of the test's
    /// own files is one of the output.
    pub(super) fn apply(patch: &[u8], game: &[u8]) -> Outcome {
        let dir = tempfile::tempdir().map_err(PatchError::Output)?;
        let [patch_path, game_path] = ["patch", "game"].map(|name| dir.path().join(name));
        std::fs::write(&patch_path, patch).map_err(PatchError::Output)?;
        std::fs::write(&game_path, game).map_err(PatchError::Output)?;
        let mut output = tempfile::tempfile().map_err(PatchError::Output)?;
        let applied = Patch::open(&patch_path)?.apply(&game_path, &mut output, &Interrupt::new());
        let after = std::fs::read(&game_path).map_err(PatchError::Output)?;
        assert_eq!(after, game);
        let verified = applied?;
        let mut result = Vec::new();
        output.rewind().map_err(PatchError::Output)?;
        output
            .read_to_end(&mut result)
            .map_err(PatchError::Output)?;
        Ok((result, verified))
    }

    /// Applies `patch` cut at every length.
    pub(super) fn truncated(patch: &[u8], game: &[u8]) -> impl Iterator<Item = (usize, Outcome)> {
        (0..patch.len()).map(|length| (length, apply(&patch[..length], game)))
    }

    /// Applies `patch` with each of its bytes changed in turn, in several ways.
    pub(super) fn corrupted(patch: &[u8], game: &[u8]) -> impl Iterator<Item = (usize, Outcome)> {
        const CHANGES: [u8; 6] = [0x01, 0x02, 0x10, 0x40, 0x80, 0xff];
        (0..patch.len()).flat_map(move |at| {
            CHANGES.into_iter().map(move |change| {
                let mut patch = patch.to_vec();
                patch[at] ^= change;
                (at, apply(&patch, game))
            })
        })
    }

    #[test]
    fn a_format_is_known_by_its_first_bytes() -> Result<(), Box<dyn std::error::Error>> {
        let format = |bytes: &[u8]| {
            let mut file = tempfile::Builder::new().suffix(".ips").tempfile()?;
            file.write_all(bytes)?;
            Ok::<_, std::io::Error>(Patch::open(file.path()).map(|patch| patch.format()))
        };
        for (bytes, expected) in [
            (&b"PATCHEOF"[..], Format::Ips),
            (b"UPS1", Format::Ups),
            (b"BPS1", Format::Bps),
            (b"\xd6\xc3\xc4\0", Format::Vcdiff),
            (b"PPF10", Format::Ppf),
            (b"PPF20", Format::Ppf),
            (b"PPF30", Format::Ppf),
        ] {
            assert_eq!(format(bytes)??, expected);
        }
        for bytes in [&b""[..], b"PATC", b"PPF4", b"PK\x03\x04", b"%XDZ004%"] {
            assert!(matches!(format(bytes)?, Err(PatchError::UnknownFormat)));
        }
        Ok(())
    }

    #[test]
    fn a_file_that_holds_something_is_never_written_to() -> Result<(), Box<dyn std::error::Error>> {
        let mut patch = tempfile::NamedTempFile::new()?;
        patch.write_all(b"PATCH\0\0\0\0\x01xEOF")?;
        let mut game = tempfile::NamedTempFile::new()?;
        game.write_all(b"game")?;
        let path = game.path().to_owned();
        let applied =
            Patch::open(patch.path())?.apply(&path, game.as_file_mut(), &Interrupt::new());
        assert!(matches!(applied, Err(PatchError::Output(_))));
        assert_eq!(std::fs::read(&path)?, b"game");
        Ok(())
    }

    #[test]
    fn a_game_that_is_missing_is_not_a_damaged_patch() -> Result<(), Box<dyn std::error::Error>> {
        let mut patch = tempfile::NamedTempFile::new()?;
        patch.write_all(b"PATCHEOF")?;
        let applied = Patch::open(patch.path())?.apply(
            &patch.path().with_extension("missing"),
            &mut tempfile::tempfile()?,
            &Interrupt::new(),
        );
        assert!(matches!(applied, Err(PatchError::Game(_))));
        Ok(())
    }

    #[test]
    fn a_patch_of_any_format_can_be_stopped() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let [patch, game] = ["patch", "game"].map(|name| dir.path().join(name));
        std::fs::write(&game, b"game")?;
        let interrupt = Interrupt::new();
        interrupt.stop();
        let ppf = [&b"PPF10"[..], &[0; 51], b"\0\0\0\0\x01x"].concat();
        let ups = sealed::tests::seal(b"UPS1\x84\x84".to_vec(), b"game", b"game");
        let bps = sealed::tests::seal(b"BPS1\x84\x84\x80\x8c".to_vec(), b"game", b"game");
        for bytes in [
            &b"PATCH\0\0\0\0\x01xEOF"[..],
            &ppf,
            &ups,
            &bps,
            b"\xd6\xc3\xc4\0\0\0\x07\x01\0\x01\x01\0x\x02",
        ] {
            std::fs::write(&patch, bytes)?;
            let mut output = tempfile::tempfile()?;
            let applied = Patch::open(&patch)?.apply(&game, &mut output, &interrupt);
            assert!(matches!(applied, Err(PatchError::Stopped)), "{applied:?}");
        }
        Ok(())
    }

    #[test]
    fn a_copy_that_reaches_itself_repeats() {
        for (start, length, expected) in [
            (0, 0, "abc"),
            (0, 2, "abcab"),
            (1, 7, "abcbcbcbcb"),
            (2, 4, "abccccc"),
        ] {
            let mut target = b"abc".to_vec();
            copy_within(&mut target, start, length);
            assert_eq!(target, expected.as_bytes());
        }
    }
}
