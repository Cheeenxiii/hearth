//! VCDIFF as xdelta3 writes it: [RFC 3284](https://www.rfc-editor.org/rfc/rfc3284) with its
//! default code table, the additions of xdelta3 (a checksum for each window, a header of its
//! own) and its compression by LZMA, which it uses unless told otherwise.
//!
//! The patched game is made of windows, one after the other. Only one is held in memory, so
//! the size of a disc does not matter.

mod instruction;
mod section;

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};

use hearth_game_files::interrupt::Interrupt;

use super::{OUTPUT_LIMIT, PatchError, Verified, copy_within, from_patch, go_on, next_byte, take};
use instruction::{Addresses, Kind};
use section::Decompressor;

/// The three letters of the format, without the version that follows them.
pub(super) const MAGIC: &[u8] = b"\xd6\xc3\xc4";

/// Largest window, and largest section of one, in bytes: the largest window that xdelta3
/// accepts. It writes windows of 8 MiB.
const WINDOW_LIMIT: u64 = 64 << 20;

/// The parts of the header, by their bit.
const HAS_COMPRESSOR: u8 = 1;
const HAS_CODE_TABLE: u8 = 2;
const HAS_APPLICATION_HEADER: u8 = 4;

/// What a window comes with, by its bit.
const FROM_GAME: u8 = 1;
const FROM_OUTPUT: u8 = 2;
const HAS_CHECKSUM: u8 = 4;

pub(super) fn apply(
    patch: &mut File,
    game: &mut File,
    output: &mut File,
    interrupt: &Interrupt,
) -> Result<Verified, PatchError> {
    let game_size = super::size(game).map_err(PatchError::Game)?;
    let mut patch = BufReader::new(patch);
    let mut decompressor = read_header(&mut patch)?;
    let mut window = Vec::new();
    let mut written = 0;
    let mut first = None;
    let mut verified = Verified::Yes;
    let mut indicator = Some(read_byte(&mut patch)?);
    while let Some(flags) = indicator {
        let origin = match flags & (FROM_GAME | FROM_OUTPUT) {
            0 => None,
            FROM_GAME => Some(Origin::Game),
            FROM_OUTPUT => Some(Origin::Output),
            _ => return Err(PatchError::Damaged),
        };
        if flags & !(FROM_GAME | FROM_OUTPUT | HAS_CHECKSUM) != 0 {
            return Err(PatchError::Damaged);
        }
        let mut segment = match origin {
            None => None,
            Some(origin) => Some(Segment {
                size: integer(&mut patch)?,
                start: integer(&mut patch)?,
                file: match origin {
                    Origin::Game => &mut *game,
                    Origin::Output => &mut *output,
                },
                origin,
            }),
        };
        let delta = Delta::read(&mut patch, flags & HAS_CHECKSUM != 0, &mut decompressor)?;
        window.clear();
        delta.build(&mut window, segment.as_mut(), interrupt)?;
        match delta.checksum {
            None => verified = Verified::No,
            Some(checksum) if checksum == adler2::adler32_slice(&window) => {}
            // The instructions made sense, so what they copied is what differs.
            Some(_) if flags & FROM_GAME != 0 => return Err(PatchError::WrongGame),
            Some(_) => return Err(PatchError::Damaged),
        }
        first.get_or_insert(window.len());
        let start = written;
        written += window.len() as u64;
        if written > OUTPUT_LIMIT {
            return Err(PatchError::TooLarge);
        }
        output
            .seek(SeekFrom::Start(start))
            .and_then(|_| output.write_all(&window))
            .map_err(PatchError::Output)?;
        indicator = next_byte(&mut patch).map_err(PatchError::Patch)?;
    }
    // Nothing marks the end of a patch. When one that was cut between two windows ends, its
    // last window is as large as the others, and the game is not whole.
    if first == Some(window.len()) && written < game_size {
        verified = Verified::No;
    }
    Ok(verified)
}

/// Reads up to the first window, and gives what decompresses the sections if the patch says
/// that some are compressed.
fn read_header(patch: &mut BufReader<&mut File>) -> Result<Option<Decompressor>, PatchError> {
    let mut magic = [0; MAGIC.len()];
    patch.read_exact(&mut magic).map_err(from_patch)?;
    if read_byte(patch)? != 0 {
        return Err(PatchError::Unsupported);
    }
    let parts = read_byte(patch)?;
    if parts & !(HAS_COMPRESSOR | HAS_CODE_TABLE | HAS_APPLICATION_HEADER) != 0 {
        return Err(PatchError::Damaged);
    }
    let decompressor = if parts & HAS_COMPRESSOR != 0 {
        Some(Decompressor::of(read_byte(patch)?)?)
    } else {
        None
    };
    // xdelta3 does not write one, and no longer reads one.
    if parts & HAS_CODE_TABLE != 0 {
        return Err(PatchError::Unsupported);
    }
    if parts & HAS_APPLICATION_HEADER != 0 {
        // The names of the files it was made from.
        let size = integer(patch)?;
        io::copy(&mut patch.take(size), &mut io::sink()).map_err(PatchError::Patch)?;
    }
    Ok(decompressor)
}

#[derive(Clone, Copy)]
enum Origin {
    Game,
    /// What was written of the patched game. xdelta3 does not do it; the RFC allows it.
    Output,
}

/// The part of a file that a window copies from.
struct Segment<'a> {
    file: &'a mut File,
    origin: Origin,
    start: u64,
    size: u64,
}

impl Segment<'_> {
    /// Appends `length` bytes of the segment to `window`, from `at`.
    fn copy(&mut self, at: u64, length: usize, window: &mut Vec<u8>) -> Result<(), PatchError> {
        let end = at.checked_add(length as u64);
        if end.is_none_or(|end| end > self.size) {
            return Err(PatchError::Damaged);
        }
        // No file reaches further, and the system would fail to look there.
        let start = self
            .start
            .checked_add(at)
            .filter(|&start| i64::try_from(start).is_ok())
            .ok_or(PatchError::Damaged)?;
        let made = window.len();
        window.resize(made + length, 0);
        self.file
            .seek(SeekFrom::Start(start))
            .and_then(|_| self.file.read_exact(&mut window[made..]))
            .map_err(|error| match (self.origin, error.kind()) {
                (Origin::Game, io::ErrorKind::UnexpectedEof) => PatchError::WrongGame,
                (Origin::Game, _) => PatchError::Game(error),
                (Origin::Output, io::ErrorKind::UnexpectedEof) => PatchError::Damaged,
                (Origin::Output, _) => PatchError::Output(error),
            })
    }
}

/// How a window is made.
struct Delta {
    /// The size of the window.
    size: usize,
    /// The bytes that the instructions add.
    data: Vec<u8>,
    instructions: Vec<u8>,
    /// Where the instructions copy from.
    addresses: Vec<u8>,
    /// The Adler-32 of the window.
    checksum: Option<u32>,
}

impl Delta {
    fn read(
        patch: &mut BufReader<&mut File>,
        has_checksum: bool,
        decompressor: &mut Option<Decompressor>,
    ) -> Result<Self, PatchError> {
        let length = integer(patch)?;
        let start = patch.stream_position().map_err(PatchError::Patch)?;
        let size = limited(integer(patch)?)?;
        let compressed = read_byte(patch)?;
        let mut sizes = [0; 3];
        for size in &mut sizes {
            *size = limited(integer(patch)?)?;
        }
        let checksum = if has_checksum {
            let mut checksum = [0; 4];
            patch.read_exact(&mut checksum).map_err(from_patch)?;
            Some(u32::from_be_bytes(checksum))
        } else {
            None
        };
        let header = patch.stream_position().map_err(PatchError::Patch)? - start;
        if header + sizes.iter().sum::<usize>() as u64 != length {
            return Err(PatchError::Damaged);
        }

        let mut sections = [const { Vec::new() }; 3];
        for (section, size) in sections.iter_mut().zip(sizes) {
            patch
                .take(size as u64)
                .read_to_end(section)
                .map_err(PatchError::Patch)?;
            if section.len() != size {
                return Err(PatchError::Damaged);
            }
        }
        match decompressor {
            Some(decompressor) => decompressor.expand(compressed, &mut sections)?,
            None if compressed != 0 => return Err(PatchError::Damaged),
            None => {}
        }
        let [data, instructions, addresses] = sections;
        Ok(Self {
            size,
            data,
            instructions,
            addresses,
            checksum,
        })
    }

    /// Appends to `window`, which is empty, all that the instructions make.
    fn build(
        &self,
        window: &mut Vec<u8>,
        mut segment: Option<&mut Segment<'_>>,
        interrupt: &Interrupt,
    ) -> Result<(), PatchError> {
        let segment_size = segment.as_ref().map_or(0, |segment| segment.size);
        let mut data = &self.data[..];
        let mut instructions = &self.instructions[..];
        let mut addresses = Addresses::new(&self.addresses);
        while let Some(&code) = instructions.split_off_first() {
            go_on(interrupt)?;
            for (kind, size) in instruction::of(code).into_iter().flatten() {
                let size = match size {
                    0 => limited(integer(&mut instructions)?)?,
                    size => size.into(),
                };
                if size > self.size - window.len() {
                    return Err(PatchError::Damaged);
                }
                match kind {
                    Kind::Run => {
                        let byte = take(&mut data, 1)?;
                        window.extend(byte.iter().cycle().take(size));
                    }
                    Kind::Add => window.extend_from_slice(take(&mut data, size)?),
                    // An address is in the segment, or after it in the window itself.
                    Kind::Copy(mode) => {
                        let here = segment_size
                            .checked_add(window.len() as u64)
                            .ok_or(PatchError::Damaged)?;
                        let address = addresses.next(mode, here)?;
                        match (&mut segment, address.checked_sub(segment_size)) {
                            (_, Some(at)) => copy_within(window, limited(at)?, size),
                            (Some(segment), None) => segment.copy(address, size, window)?,
                            (None, None) => return Err(PatchError::Damaged),
                        }
                    }
                }
            }
        }
        if window.len() != self.size || !data.is_empty() || !addresses.is_empty() {
            return Err(PatchError::Damaged);
        }
        Ok(())
    }
}

/// An integer of VCDIFF: seven bits a byte, the highest first, all but the last byte marked.
fn integer(patch: &mut impl BufRead) -> Result<u64, PatchError> {
    let mut value = 0_u64;
    loop {
        let byte = read_byte(patch)?;
        value = value
            .checked_mul(0x80)
            .map(|value| value | u64::from(byte & 0x7f))
            .ok_or(PatchError::Damaged)?;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
}

fn read_byte(patch: &mut impl BufRead) -> Result<u8, PatchError> {
    next_byte(patch)
        .map_err(PatchError::Patch)?
        .ok_or(PatchError::Damaged)
}

/// A size within a window.
fn limited(size: u64) -> Result<usize, PatchError> {
    if size > WINDOW_LIMIT {
        return Err(PatchError::TooLarge);
    }
    usize::try_from(size).map_err(|_| PatchError::TooLarge)
}

#[cfg(test)]
mod tests;
