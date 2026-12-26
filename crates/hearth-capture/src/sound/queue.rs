//! From the thread of the sound to that of the reader, without a lock.

use std::sync::Arc;
use std::time::Duration;

use rtrb::{Consumer, Producer, RingBuffer};
use rustix::event::{EventfdFlags, eventfd};
use rustix::fd::OwnedFd;
use rustix::io::{Errno, read, write};

use super::{Block, CHANNELS, RATE};

/// What a reader that is late can still get: 250 ms, in samples.
const SAMPLES: usize = RATE as usize / 4 * CHANNELS;
/// The blocks of that sound, down to 32 frames each, the smallest that PipeWire makes.
const BLOCKS: usize = SAMPLES / CHANNELS / 32;

/// What goes with the samples of one block.
struct Header {
    time: Duration,
    follows: bool,
    samples: usize,
}

/// Wakes the reader.
struct Bell(OwnedFd);

impl Bell {
    fn ring(&self) {
        // It fails only at the end of a count of 64 bits, and the reader is awake then.
        let _ = write(&self.0, &1_u64.to_ne_bytes());
    }

    fn wait(&self) -> Result<(), Errno> {
        let mut count = [0; size_of::<u64>()];
        rustix::io::retry_on_intr(|| read(&self.0, &mut count)).map(drop)
    }
}

/// Rings when it is dropped.
struct LastRing(Arc<Bell>);

impl Drop for LastRing {
    fn drop(&mut self) {
        self.0.ring();
    }
}

/// The end that the thread of the sound writes to. Once it is dropped, the reader gets what is
/// left, then the end.
pub(super) struct Writer {
    samples: Producer<f32>,
    headers: Producer<Header>,
    /// Whether the last block found no room.
    lost: bool,
    /// The last field, since the reader looks at the others when it rings.
    bell: LastRing,
}

pub(super) fn queue() -> Result<(Writer, Blocks), Errno> {
    let bell = Arc::new(Bell(eventfd(0, EventfdFlags::CLOEXEC)?));
    let (samples, samples_out) = RingBuffer::new(SAMPLES);
    let (headers, headers_out) = RingBuffer::new(BLOCKS);
    let writer = Writer {
        samples,
        headers,
        lost: false,
        bell: LastRing(Arc::clone(&bell)),
    };
    let blocks = Blocks {
        samples: samples_out,
        headers: headers_out,
        bell,
        block: Vec::with_capacity(SAMPLES),
    };
    Ok((writer, blocks))
}

impl Writer {
    /// Hands over `frames`, or nothing if the reader left no room for all of them. It neither
    /// waits nor takes memory.
    pub(super) fn write(
        &mut self,
        time: Duration,
        follows: bool,
        frames: impl ExactSizeIterator<Item = [f32; CHANNELS]>,
    ) {
        let samples = frames.len() * CHANNELS;
        let header = Header {
            time,
            follows: follows && !self.lost,
            samples,
        };
        self.lost = true;
        if self.headers.is_full() {
            return;
        }
        let Ok(chunk) = self.samples.write_chunk_uninit(samples) else {
            return;
        };
        chunk.fill_from_iter(frames.flatten());
        self.lost = self.headers.push(header).is_err();
        self.bell.0.ring();
    }
}

/// The sound of the game, block after block, for a thread of its own.
pub struct Blocks {
    samples: Consumer<f32>,
    headers: Consumer<Header>,
    bell: Arc<Bell>,
    block: Vec<f32>,
}

impl Blocks {
    /// Waits for the next block. There is none while the game plays nothing, however long that
    /// is, and `None` once the capture has ended: [`Sound`](super::Sound) was dropped, or the
    /// sound server left.
    ///
    /// A reader that is more than 250 ms late loses the blocks that find no room.
    #[expect(
        clippy::should_implement_trait,
        reason = "a block borrows the reader, which an iterator cannot express"
    )]
    pub fn next(&mut self) -> Option<Block<'_>> {
        let header = loop {
            // Read first: what was written before the end is still to be had.
            let ended = self.headers.is_abandoned();
            if let Ok(header) = self.headers.pop() {
                break header;
            }
            if ended || self.bell.wait().is_err() {
                return None;
            }
        };
        self.block.clear();
        self.block
            .extend(self.samples.read_chunk(header.samples).ok()?);
        Some(Block {
            time: header.time,
            follows: header.follows,
            samples: &self.block,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use super::{SAMPLES, queue};
    use crate::sound::CHANNELS;

    const MILLISECOND: Duration = Duration::from_millis(1);

    #[test]
    fn blocks_come_in_order_and_then_the_end() -> Result<(), rustix::io::Errno> {
        let (mut writer, mut blocks) = queue()?;
        let reader = thread::spawn(move || {
            let mut got = Vec::new();
            while let Some(block) = blocks.next() {
                got.push((block.time, block.follows, block.samples.to_vec()));
            }
            got
        });
        writer.write(MILLISECOND, false, [[0.1, 0.2], [0.3, 0.4]].into_iter());
        writer.write(2 * MILLISECOND, true, [[0.5, 0.6]].into_iter());
        drop(writer);
        assert_eq!(
            reader.join().ok(),
            Some(vec![
                (MILLISECOND, false, vec![0.1, 0.2, 0.3, 0.4]),
                (2 * MILLISECOND, true, vec![0.5, 0.6]),
            ])
        );
        Ok(())
    }

    #[test]
    fn a_block_after_a_lost_one_does_not_follow() -> Result<(), rustix::io::Errno> {
        let (mut writer, mut blocks) = queue()?;
        let half = || std::iter::repeat_n([0.5, 0.5], SAMPLES / CHANNELS / 2);
        writer.write(MILLISECOND, true, half());
        writer.write(2 * MILLISECOND, true, half());
        writer.write(3 * MILLISECOND, true, half());
        assert_eq!(blocks.next().map(|block| block.time), Some(MILLISECOND));
        writer.write(4 * MILLISECOND, true, half());
        writer.write(5 * MILLISECOND, true, half());
        assert_eq!(
            blocks.next().map(|block| (block.time, block.follows)),
            Some((2 * MILLISECOND, true))
        );
        assert_eq!(
            blocks.next().map(|block| (block.time, block.follows)),
            Some((4 * MILLISECOND, false))
        );
        Ok(())
    }
}
