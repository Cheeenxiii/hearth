//! The producer side of the buffer: resamples the core's samples to the
//! output rate and writes them to the ring.
//!
//! Resampling happens on the caller's thread, not in the process callback, so
//! the callback only copies and the ratio can follow the ring's fill level.

use anyhow::{Context, Result};
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Adjustable, Async, FixedAsync, Resampler, SincInterpolationParameters, SincInterpolationType,
    WindowFunction,
};

use super::rate::{MAX_DEVIATION, RateController};
use crate::libretro;
use crate::pacing::LOCK_TOLERANCE;

/// Sample rate of the PipeWire stream.
pub const OUTPUT_RATE: u32 = libretro::TARGET_SAMPLE_RATE;

/// Interleaved channels: the core delivers stereo.
pub const CHANNELS: usize = 2;

/// Input frames consumed per resampler call, about 8 ms of core audio at
/// 32 kHz. Smaller chunks react to the fill level sooner and add less delay
/// before samples reach the ring; larger ones cost less per frame.
const CHUNK_FRAMES: usize = 256;

/// The range the resampler accepts around its nominal ratio: the controller's
/// deviation and the game's speed, with headroom so rounding never leaves it.
const MAX_RELATIVE_RATIO: f64 = 1.0 + 2.0 * (MAX_DEVIATION + LOCK_TOLERANCE);

/// Writes resampled audio to the ring and steers the resampling ratio from
/// the ring's fill level and the game's speed.
pub struct Producer {
    ring: rtrb::Producer<f32>,
    ring_samples: usize,
    resampler: Async<f32>,
    controller: RateController,
    /// How fast the game runs, relative to its own rate.
    speed: f64,
    pending: Vec<f32>,
    resampled: Vec<f32>,
    frames_produced: u64,
    dropped_samples: u64,
}

fn build_resampler(source_rate: f64) -> Result<Async<f32>> {
    anyhow::ensure!(
        source_rate.is_finite() && source_rate > 0.0,
        "invalid source sample rate {source_rate}"
    );
    let parameters = SincInterpolationParameters {
        sinc_len: 128,
        f_cutoff: None,
        oversampling_factor: 128,
        interpolation: SincInterpolationType::Cubic,
        window: WindowFunction::BlackmanHarris2,
    };
    Async::new_sinc(
        f64::from(OUTPUT_RATE) / source_rate,
        MAX_RELATIVE_RATIO,
        &parameters,
        CHUNK_FRAMES,
        CHANNELS,
        FixedAsync::Input,
    )
    .with_context(|| format!("cannot resample from {source_rate} Hz to {OUTPUT_RATE} Hz"))
}

impl Producer {
    /// A producer writing into `ring`, whose capacity is `ring_samples`, with
    /// `target_frames` as the fill level to hold.
    pub fn new(
        ring: rtrb::Producer<f32>,
        ring_samples: usize,
        target_frames: usize,
        source_rate: f64,
    ) -> Result<Producer> {
        let resampler = build_resampler(source_rate)?;
        let resampled = vec![0.0; resampler.output_frames_max() * CHANNELS];
        Ok(Producer {
            ring,
            ring_samples,
            resampler,
            controller: RateController::new(target_frames),
            speed: 1.0,
            pending: Vec::with_capacity(8 * CHUNK_FRAMES * CHANNELS),
            resampled,
            frames_produced: 0,
            dropped_samples: 0,
        })
    }

    /// Output frames resampled since creation, whether or not they fitted in the ring.
    pub fn frames_produced(&self) -> u64 {
        self.frames_produced
    }

    /// Samples dropped since creation because the ring was full.
    pub fn dropped_samples(&self) -> u64 {
        self.dropped_samples
    }

    /// Resamples `samples` (interleaved stereo at the source rate) into the
    /// ring. Samples that do not fit are dropped.
    pub fn push(&mut self, samples: &[i16]) {
        let whole_frames = samples.len() - samples.len() % CHANNELS;
        self.pending.extend(
            samples[..whole_frames]
                .iter()
                .map(|&sample| f32::from(sample) / 32768.0),
        );
        while self.pending.len() >= CHUNK_FRAMES * CHANNELS {
            if let Err(error) = self.process_chunk() {
                tracing::error!(error = %format!("{error:#}"), "audio resampling failed, dropping buffered input");
                self.pending.clear();
            }
        }
    }

    fn process_chunk(&mut self) -> Result<()> {
        let ratio = self.controller.update(self.fill_frames()) / self.speed;
        self.resampler.set_resample_ratio_relative(ratio, true)?;

        let input = InterleavedSlice::new(
            &self.pending[..CHUNK_FRAMES * CHANNELS],
            CHANNELS,
            CHUNK_FRAMES,
        )?;
        let output_frames = self.resampled.len() / CHANNELS;
        let mut output = InterleavedSlice::new_mut(&mut self.resampled, CHANNELS, output_frames)?;
        let (_, produced) = self
            .resampler
            .process_into_buffer(&input, &mut output, None)?;
        self.pending.drain(..CHUNK_FRAMES * CHANNELS);
        self.write_to_ring(produced * CHANNELS);
        Ok(())
    }

    fn write_to_ring(&mut self, samples: usize) {
        self.frames_produced += (samples / CHANNELS) as u64;
        let writable = samples.min(self.ring.slots()) & !(CHANNELS - 1);
        if let Ok(mut chunk) = self.ring.write_chunk(writable) {
            let (first, second) = chunk.as_mut_slices();
            let (head, tail) = self.resampled[..writable].split_at(first.len());
            first.copy_from_slice(head);
            second.copy_from_slice(tail);
            chunk.commit_all();
        }
        self.dropped_samples += (samples - writable) as u64;
    }

    /// Frames currently buffered between the producer and the device.
    pub fn fill_frames(&self) -> usize {
        (self.ring_samples - self.ring.slots()) / CHANNELS
    }

    /// Follows a change of the game's speed, which stays within
    /// [`LOCK_TOLERANCE`] of 1. The resampler carries on, so the sound does too.
    pub fn set_speed(&mut self, speed: f64) {
        self.speed = speed;
    }

    /// Switches to a new source rate. Buffered samples are kept, the
    /// resampler's history is not.
    pub fn set_source_rate(&mut self, source_rate: f64) -> Result<()> {
        self.resampler = build_resampler(source_rate)?;
        self.resampled
            .resize(self.resampler.output_frames_max() * CHANNELS, 0.0);
        Ok(())
    }

    /// Forgets input not yet resampled and the resampler's history. The ring
    /// itself is emptied by the consumer.
    pub fn reset(&mut self) {
        self.pending.clear();
        self.resampler.reset();
        self.controller.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    const RING_SAMPLES: usize = 24_000;
    const TARGET: usize = 3_840;

    fn setup(source_rate: f64) -> Result<(Producer, rtrb::Consumer<f32>)> {
        let (ring, consumer) = rtrb::RingBuffer::new(RING_SAMPLES);
        let producer = Producer::new(ring, RING_SAMPLES, TARGET, source_rate)?;
        Ok((producer, consumer))
    }

    fn sine(frequency: f64, rate: f64, frames: usize) -> Vec<i16> {
        (0..frames)
            .flat_map(|n| {
                let value = (std::f64::consts::TAU * frequency * n as f64 / rate).sin();
                let sample = (value * 16_000.0) as i16;
                [sample, sample]
            })
            .collect()
    }

    fn drain(consumer: &mut rtrb::Consumer<f32>) -> Result<Vec<f32>> {
        let chunk = consumer.read_chunk(consumer.slots())?;
        let (a, b) = chunk.as_slices();
        let samples = [a, b].concat();
        chunk.commit_all();
        Ok(samples)
    }

    /// Frequency of a left channel by Goertzel at candidate frequencies.
    fn dominant_frequency(interleaved: &[f32], rate: f64, candidates: &[f64]) -> Option<f64> {
        let left: Vec<f64> = interleaved
            .iter()
            .step_by(2)
            .map(|&s| f64::from(s))
            .collect();
        let power = |frequency: f64| {
            let w = std::f64::consts::TAU * frequency / rate;
            let (mut s1, mut s2) = (0.0, 0.0);
            for &x in &left {
                let s = x + 2.0 * w.cos() * s1 - s2;
                s2 = s1;
                s1 = s;
            }
            s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2
        };
        candidates
            .iter()
            .copied()
            .max_by(|a, b| power(*a).total_cmp(&power(*b)))
    }

    #[test]
    fn keeps_the_pitch_of_a_sine() -> Result<()> {
        let (mut producer, mut consumer) = setup(32_768.0)?;
        producer.push(&sine(1_000.0, 32_768.0, 32_768 / 2));
        let output = drain(&mut consumer)?;
        let skip = 2 * 2_000;
        let candidates: Vec<f64> = (900..=1_100).step_by(5).map(f64::from).collect();
        let found = dominant_frequency(&output[skip..], f64::from(OUTPUT_RATE), &candidates)
            .context("no candidates")?;
        assert!((found - 1_000.0).abs() <= 5.0, "found {found} Hz");
        Ok(())
    }

    #[test]
    fn produces_the_expected_number_of_frames() -> Result<()> {
        let (mut producer, mut consumer) = setup(32_768.0)?;
        let mut frames = 0;
        for _ in 0..10 {
            producer.push(&sine(440.0, 32_768.0, 32_768 / 10));
            frames += drain(&mut consumer)?.len() / 2;
        }
        // The resampler holds back less than one chunk of input.
        let expected = 48_000.0 * (1.0 - CHUNK_FRAMES as f64 / 32_768.0);
        assert!(
            (frames as f64 - expected).abs() < 0.01 * 48_000.0,
            "{frames} frames"
        );
        Ok(())
    }

    #[test]
    fn drops_what_does_not_fit_and_counts_it() -> Result<()> {
        let (mut producer, _consumer) = setup(32_768.0)?;
        producer.push(&sine(440.0, 32_768.0, 32_768 * 2));
        assert!(producer.dropped_samples() > 0);
        assert_eq!(producer.fill_frames(), RING_SAMPLES / 2);
        Ok(())
    }

    #[test]
    fn ignores_a_trailing_odd_sample() -> Result<()> {
        let (mut producer, mut consumer) = setup(32_768.0)?;
        let mut samples = sine(440.0, 32_768.0, 4 * CHUNK_FRAMES);
        samples.push(1);
        producer.push(&samples);
        assert_eq!(drain(&mut consumer)?.len() % 2, 0);
        Ok(())
    }

    /// Harsher than a game that moves between displays, whose speed changes
    /// once at each move.
    #[test]
    fn a_speed_that_changes_at_every_frame_leaves_no_gap() -> Result<()> {
        let (mut producer, mut consumer) = setup(32_768.0)?;
        let mut output = Vec::new();
        let tone = sine(1_000.0, 32_768.0, 32_768);
        for (frame, samples) in tone.chunks(548 * CHANNELS).enumerate() {
            let jitter = if frame % 2 == 0 { 0.0005 } else { -0.0005 };
            producer.set_speed(1.0046 + jitter);
            producer.push(samples);
            output.extend(drain(&mut consumer)?);
        }
        let left: Vec<f32> = output.iter().step_by(CHANNELS).copied().collect();
        // The resampler starts from silence. A tone of 1 kHz peaks in every
        // stretch of a millisecond.
        for (index, period) in left[200..].chunks_exact(48).enumerate() {
            let peak = period.iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
            assert!(peak > 0.45, "peak {peak} at {index} ms");
        }
        Ok(())
    }

    #[test]
    fn follows_the_display_at_both_ends_of_the_tolerance() -> Result<()> {
        for speed in [1.0 / (1.0 + LOCK_TOLERANCE), 1.0 / (1.0 - LOCK_TOLERANCE)] {
            let (mut producer, mut consumer) = setup(32_768.0)?;
            producer.set_speed(speed);
            let mut frames = 0;
            for _ in 0..10 {
                producer.push(&sine(440.0, 32_768.0, 32_768 / 10));
                frames += drain(&mut consumer)?.len() / CHANNELS;
            }
            let expected = 48_000.0 / speed * (1.0 - CHUNK_FRAMES as f64 / 32_768.0);
            assert!(
                (frames as f64 - expected).abs() < 0.008 * 48_000.0,
                "{frames} frames at speed {speed}, expected {expected}"
            );
        }
        Ok(())
    }

    #[test]
    fn rejects_an_invalid_rate() -> Result<()> {
        let (ring, _consumer) = rtrb::RingBuffer::new(RING_SAMPLES);
        assert!(Producer::new(ring, RING_SAMPLES, TARGET, 0.0).is_err());
        let (mut producer, _consumer) = setup(32_768.0)?;
        assert!(producer.set_source_rate(f64::NAN).is_err());
        assert!(producer.set_source_rate(44_100.0).is_ok());
        Ok(())
    }

    #[test]
    fn reset_discards_pending_input() -> Result<()> {
        let (mut producer, mut consumer) = setup(32_768.0)?;
        producer.push(&sine(440.0, 32_768.0, CHUNK_FRAMES - 1));
        producer.reset();
        producer.push(&sine(440.0, 32_768.0, 1));
        assert!(drain(&mut consumer)?.is_empty());
        Ok(())
    }

    /// The producer runs at the nominal source rate while the device clock is
    /// 0.1 % fast, then 0.1 % slow: the fill must settle near the target
    /// without dropping samples or running dry.
    #[test]
    fn follows_a_drifting_device_clock() -> Result<()> {
        for device_rate in [48_000.0 * 1.001, 48_000.0 * 0.999] {
            let (mut producer, mut consumer) = setup(32_768.0)?;
            let (mut source_debt, mut device_debt) = (0.0_f64, 0.0_f64);
            let mut started = false;
            let mut fills = Vec::new();
            for step in 0..1_600 {
                source_debt += 32_768.0 / 100.0;
                let frames = source_debt as usize;
                source_debt -= frames as f64;
                producer.push(&sine(440.0, 32_768.0, frames));

                started |= producer.fill_frames() >= TARGET;
                if started {
                    device_debt += device_rate / 100.0;
                    let frames = (device_debt as usize).min(consumer.slots() / 2);
                    device_debt -= frames as f64;
                    consumer.read_chunk(frames * 2)?.commit_all();
                }
                if step >= 1_000 {
                    fills.push(producer.fill_frames());
                }
            }
            assert_eq!(producer.dropped_samples(), 0);
            let min = fills.iter().copied().min().context("no samples")?;
            let max = fills.iter().copied().max().context("no samples")?;
            assert!(
                min > TARGET * 85 / 100 && max < TARGET * 115 / 100,
                "fill {min}..{max}"
            );
        }
        Ok(())
    }
}
