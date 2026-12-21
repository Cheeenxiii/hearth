//! The consumer side of the buffer: what the process callback plays.

/// What one call to [`Playout::fill`] produced.
#[derive(Debug, PartialEq, Eq)]
pub enum Fill {
    /// Samples from the buffer.
    Played,
    /// Silence while the buffer fills to its start level.
    Priming,
    /// Silence because the buffer ran dry; priming starts over.
    Underrun,
}

/// Reads interleaved samples from the ring and decides when playback may start.
#[derive(Debug)]
pub struct Playout {
    consumer: rtrb::Consumer<f32>,
    start_level: usize,
    primed: bool,
}

impl Playout {
    /// Playback starts once `start_level` samples are buffered. It restarts
    /// from silence after an underrun for the same reason: a buffer that just
    /// ran dry would otherwise underrun again at every callback.
    pub fn new(consumer: rtrb::Consumer<f32>, start_level: usize) -> Playout {
        Playout {
            consumer,
            start_level,
            primed: false,
        }
    }

    /// Fills `out` with buffered samples or silence. Real-time safe.
    pub fn fill(&mut self, out: &mut [f32]) -> Fill {
        let available = self.consumer.slots();
        if !self.primed {
            if available < self.start_level.max(out.len()) {
                out.fill(0.0);
                return Fill::Priming;
            }
            self.primed = true;
        }
        if available < out.len() {
            out.fill(0.0);
            self.primed = false;
            return Fill::Underrun;
        }
        match self.consumer.read_chunk(out.len()) {
            Ok(chunk) => {
                let (first, second) = chunk.as_slices();
                let (head, tail) = out.split_at_mut(first.len());
                head.copy_from_slice(first);
                tail.copy_from_slice(second);
                chunk.commit_all();
                Fill::Played
            }
            Err(_) => {
                out.fill(0.0);
                Fill::Underrun
            }
        }
    }

    /// Drops every buffered sample and returns to priming.
    pub fn discard(&mut self) {
        let buffered = self.consumer.slots();
        if let Ok(chunk) = self.consumer.read_chunk(buffered) {
            chunk.commit_all();
        }
        self.primed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(start_level: usize) -> (rtrb::Producer<f32>, Playout) {
        let (producer, consumer) = rtrb::RingBuffer::new(64);
        (producer, Playout::new(consumer, start_level))
    }

    fn push(producer: &mut rtrb::Producer<f32>, n: usize, value: f32) {
        for _ in 0..n {
            assert!(producer.push(value).is_ok());
        }
    }

    #[test]
    fn plays_silence_until_start_level() {
        let (mut producer, mut playout) = setup(16);
        let mut out = [1.0; 8];
        push(&mut producer, 8, 0.5);
        assert_eq!(playout.fill(&mut out), Fill::Priming);
        assert_eq!(out, [0.0; 8]);
        push(&mut producer, 8, 0.5);
        assert_eq!(playout.fill(&mut out), Fill::Played);
        assert_eq!(out, [0.5; 8]);
    }

    #[test]
    fn underrun_returns_to_priming() {
        let (mut producer, mut playout) = setup(8);
        let mut out = [0.0; 8];
        push(&mut producer, 8, 0.25);
        assert_eq!(playout.fill(&mut out), Fill::Played);
        assert_eq!(playout.fill(&mut out), Fill::Underrun);
        push(&mut producer, 4, 0.25);
        assert_eq!(playout.fill(&mut out), Fill::Priming);
        push(&mut producer, 4, 0.25);
        assert_eq!(playout.fill(&mut out), Fill::Played);
    }

    #[test]
    fn reads_across_the_ring_wrap() {
        let (mut producer, mut playout) = setup(8);
        let mut out = [0.0; 8];
        for round in 0..20 {
            let value = round as f32;
            push(&mut producer, 8, value);
            assert_eq!(playout.fill(&mut out), Fill::Played);
            assert_eq!(out, [value; 8]);
        }
    }

    #[test]
    fn discard_empties_the_buffer_and_restarts_priming() {
        let (mut producer, mut playout) = setup(8);
        let mut out = [0.0; 8];
        push(&mut producer, 32, 0.75);
        assert_eq!(playout.fill(&mut out), Fill::Played);
        playout.discard();
        assert_eq!(producer.slots(), 64);
        push(&mut producer, 8, 0.1);
        assert_eq!(playout.fill(&mut out), Fill::Played);
        assert_eq!(out, [0.1; 8]);
    }
}
