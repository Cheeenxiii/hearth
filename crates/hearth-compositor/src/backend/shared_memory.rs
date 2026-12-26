//! Writes pictures to the shared memory of a client.
//!
//! The client can write there at the same time, so the memory is only reached
//! through pointers; this module is the only place that does.
#![allow(unsafe_code)]

use anyhow::Context;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::wayland::shm::with_buffer_contents_mut;

const BYTES_PER_PIXEL: usize = 4;

/// Copies `picture`, whose rows follow one another, to `buffer`, of the same
/// size and 4 bytes for each pixel. The memory may be gone, which ends its
/// client.
pub fn write(buffer: &WlBuffer, picture: &[u8]) -> anyhow::Result<()> {
    with_buffer_contents_mut(buffer, |memory, length, layout| {
        let row = usize::try_from(layout.width)? * BYTES_PER_PIXEL;
        let rows = usize::try_from(layout.height)?;
        let offset = usize::try_from(layout.offset)?;
        let stride = usize::try_from(layout.stride)?;
        anyhow::ensure!(picture.len() == row * rows, "not a picture of that size");
        for (index, pixels) in picture.chunks_exact(row.max(1)).enumerate() {
            let start = offset + index * stride;
            anyhow::ensure!(start + row <= length, "the memory is too short");
            // SAFETY: `memory` is valid for `length` bytes, among which the row
            // was just checked to be, and `picture` is memory of our own.
            unsafe {
                memory
                    .add(start)
                    .copy_from_nonoverlapping(pixels.as_ptr(), row);
            }
        }
        Ok(())
    })
    .context("cannot write to the shared memory of a client")?
}
