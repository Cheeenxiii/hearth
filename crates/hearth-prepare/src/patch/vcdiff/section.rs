//! The compression that xdelta3 adds to the sections of a window.
//!
//! xdelta3 can use three compressors. LZMA is its default since version 3.0.11, where it was
//! built with it. The two others, DJW and FGK, are its own, have no specification, and are
//! used only when asked for.

use std::io;

use lzma_rust2::{Action, XzStream};

use super::super::PatchError;
use super::{integer, limited};

/// The numbers of the compressors. They are not registered; xdelta3 chose them.
const DJW: u8 = 1;
const LZMA: u8 = 2;
const FGK: u8 = 16;

/// The memory for each kind of section, in KiB: the largest dictionary that xdelta3 asks for,
/// of 64 MiB, and what comes with it.
const MEMORY: u32 = 65 << 10;

/// Decompresses the data, the instructions and the addresses. All the sections of one kind
/// are one XZ stream, which goes on from window to window and never ends.
pub(super) struct Decompressor([XzStream; 3]);

impl Decompressor {
    pub fn of(compressor: u8) -> Result<Self, PatchError> {
        match compressor {
            LZMA => Ok(Self(std::array::from_fn(|_| {
                XzStream::new_mem_limit(false, MEMORY)
            }))),
            DJW => Err(PatchError::UnsupportedCompression("DJW")),
            FGK => Err(PatchError::UnsupportedCompression("FGK")),
            _ => Err(PatchError::Unsupported),
        }
    }

    /// Replaces those of `sections` whose bit is set in `compressed` with what they hold.
    pub fn expand(
        &mut self,
        compressed: u8,
        sections: &mut [Vec<u8>; 3],
    ) -> Result<(), PatchError> {
        if compressed >> sections.len() != 0 {
            return Err(PatchError::Damaged);
        }
        for (index, (stream, section)) in self.0.iter_mut().zip(sections).enumerate() {
            if compressed & 1 << index != 0 {
                *section = expand(stream, section)?;
            }
        }
        Ok(())
    }
}

/// What `section` holds, after its size.
fn expand(stream: &mut XzStream, mut section: &[u8]) -> Result<Vec<u8>, PatchError> {
    let size = limited(integer(&mut section)?)?;
    let mut expanded = vec![0; size];
    let mut made = 0;
    loop {
        let step = stream
            .process(section, &mut expanded[made..], Action::Run)
            .map_err(|error| match error.kind() {
                io::ErrorKind::OutOfMemory => PatchError::TooLarge,
                _ => PatchError::Damaged,
            })?;
        section = &section[step.bytes_consumed..];
        made += step.bytes_produced;
        if step.bytes_consumed == 0 && step.bytes_produced == 0 {
            break;
        }
    }
    if made != size || !section.is_empty() {
        return Err(PatchError::Damaged);
    }
    Ok(expanded)
}
