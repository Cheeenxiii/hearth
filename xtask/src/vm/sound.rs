//! What the machine's sound card played, recorded by QEMU as a WAV file. It proves what
//! the guest cannot report: that the game's sound reached the hardware, and for how long.
//! Left and right are mixed into one channel, so it does not prove that both play.

use std::fs::File;
use std::io::{BufReader, ErrorKind, Read};
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Serialize;

/// The recording: 16-bit samples of one channel.
pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: u16 = 1;
const BITS: u16 = 16;

/// Length of the header QEMU writes before the samples.
const HEADER_LEN: usize = 44;

/// Samples in the stretches whose loudness is measured: a tenth of a second.
const BLOCK_SAMPLES: usize = SAMPLE_RATE as usize / 10;

/// Samples in a cycle of the square wave of the test ROM and of the Windows test game: 109 at
/// 440 Hz and, in the ROM while A is held, 55 at 880 Hz. The cycle where the tone changes has
/// a length in between. The margin is for the pitch of the ROM, which moves by up to 1.5 % as
/// the game host follows the display and the sound card.
const CYCLE: std::ops::RangeInclusive<usize> = 52..=112;

/// Smallest swing of the samples that counts as heard, out of 65536: about 60 dB below the
/// loudest sound.
const MIN_SWING: i32 = 64;

/// Time for which the game may run unheard, in seconds: the sound's start, and glitches,
/// which a slow virtual machine can cause.
const MAX_UNHEARD_SECONDS: u32 = 10;

/// The test game's sound in the recording. The recording stops while the guest uses no sound
/// card, so its length says nothing and only the time heard counts.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Sound {
    /// Time for which the test game's tone was heard.
    heard_seconds: u32,
    /// Times the tone stopped and came back: when the game was paused, and glitches.
    interruptions: u32,
    /// Largest swing of the samples, out of 65536.
    swing: i32,
}

impl Sound {
    pub fn read(recording: &Path) -> Result<Self> {
        File::open(recording)
            .map_err(anyhow::Error::from)
            .and_then(|file| Self::parse(BufReader::new(file)))
            .with_context(|| format!("failed to read {}", recording.display()))
    }

    fn parse(mut wav: impl Read) -> Result<Self> {
        let mut header = [0; HEADER_LEN];
        wav.read_exact(&mut header)?;
        if header[..4] != *b"RIFF"
            || header[8..12] != *b"WAVE"
            || header[22..24] != CHANNELS.to_le_bytes()
            || header[24..28] != SAMPLE_RATE.to_le_bytes()
            || header[34..36] != BITS.to_le_bytes()
        {
            bail!("not a WAV file of {CHANNELS} channel at {SAMPLE_RATE} Hz and {BITS} bits");
        }

        let (mut heard, mut interruptions, mut swing) = (0, 0, 0);
        let mut last_rise = None;
        let mut previous = 0;
        let mut start = 0;
        let mut block = [0; BLOCK_SAMPLES * 2];
        while read_block(&mut wav, &mut block)? {
            let samples: Vec<i32> = block
                .chunks_exact(2)
                .map(|bytes| i32::from(i16::from_le_bytes([bytes[0], bytes[1]])))
                .collect();
            let low = samples.iter().copied().min().unwrap_or_default();
            let high = samples.iter().copied().max().unwrap_or_default();
            swing = swing.max(high - low);
            if high - low >= MIN_SWING {
                let middle = i32::midpoint(low, high);
                for (index, &sample) in samples.iter().enumerate() {
                    let before = std::mem::replace(&mut previous, sample);
                    if before > middle || sample <= middle {
                        continue;
                    }
                    let rise = start + index;
                    if let Some(cycle) = last_rise.map(|last| rise - last) {
                        if CYCLE.contains(&cycle) {
                            heard += cycle;
                        } else {
                            interruptions += 1;
                        }
                    }
                    last_rise = Some(rise);
                }
            }
            previous = samples[BLOCK_SAMPLES - 1];
            start += BLOCK_SAMPLES;
        }
        Ok(Self {
            heard_seconds: u32::try_from(heard / SAMPLE_RATE as usize)?,
            interruptions,
            swing,
        })
    }

    /// Checks that the game was heard while it ran, for `ran` seconds with `resumes` pauses.
    /// The sound may take a quarter of a second to come back after each pause.
    pub fn check(&self, ran: u32, resumes: u32) -> Result<()> {
        if self.heard_seconds + MAX_UNHEARD_SECONDS + resumes / 4 < ran {
            bail!(
                "the game was heard for {}s of the {ran}s it ran, with {resumes} pauses",
                self.heard_seconds
            );
        }
        Ok(())
    }
}

/// Fills `block` from `wav`, or returns false when less than a block is left.
fn read_block(wav: &mut impl Read, block: &mut [u8]) -> Result<bool> {
    match wav.read_exact(block) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == ErrorKind::UnexpectedEof => Ok(false),
        Err(err) => Err(err.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A recording of square waves and silences: frequency, or 0, and milliseconds.
    fn wav(parts: &[(u32, u32)], swing: i16) -> Vec<u8> {
        let mut wav = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0".to_vec();
        wav.extend(CHANNELS.to_le_bytes());
        wav.extend(SAMPLE_RATE.to_le_bytes());
        wav.extend((SAMPLE_RATE * 2).to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(BITS.to_le_bytes());
        wav.extend(b"data\0\0\0\0");
        for &(frequency, milliseconds) in parts {
            for sample in 0..u64::from(milliseconds * (SAMPLE_RATE / 1000)) {
                let half_cycles = sample * u64::from(frequency) * 2 / u64::from(SAMPLE_RATE);
                let high = half_cycles % 2 == 1;
                wav.extend((if high { swing } else { 0 }).to_le_bytes());
            }
        }
        wav
    }

    fn sound(parts: &[(u32, u32)]) -> Result<Sound> {
        Sound::parse(wav(parts, 200).as_slice())
    }

    #[test]
    fn hears_both_tones_and_counts_interruptions() -> Result<()> {
        assert_eq!(
            sound(&[
                (0, 700),
                (440, 3050),
                (880, 1050),
                (0, 300),
                (440, 2050),
                (0, 1500)
            ])?,
            Sound {
                heard_seconds: 6,
                interruptions: 1,
                swing: 200,
            }
        );
        Ok(())
    }

    #[test]
    fn a_tone_of_any_phase_is_heard_whole() -> Result<()> {
        for frequency in [437, 441, 443, 877, 883] {
            let sound = sound(&[(frequency, 60_100)])?;
            assert_eq!((sound.heard_seconds, sound.interruptions), (60, 0));
        }
        Ok(())
    }

    #[test]
    fn a_glitch_costs_its_own_length() -> Result<()> {
        let glitches = [(440, 180), (0, 20)].repeat(50);
        let sound = sound(&glitches)?;
        assert_eq!(sound.heard_seconds, 8);
        assert_eq!(sound.interruptions, 49);
        Ok(())
    }

    #[test]
    fn silence_and_other_sounds_are_not_the_game() -> Result<()> {
        assert_eq!(sound(&[(0, 5000)])?.heard_seconds, 0);
        assert_eq!(sound(&[(100, 2500), (3000, 2500)])?.heard_seconds, 0);
        let faint = Sound::parse(wav(&[(440, 5000)], 50).as_slice())?;
        assert_eq!((faint.heard_seconds, faint.swing), (0, 50));
        Ok(())
    }

    #[test]
    fn the_game_must_be_heard_while_it_runs() {
        let check = |heard_seconds, ran, resumes| {
            Sound {
                heard_seconds,
                interruptions: 12,
                swing: 200,
            }
            .check(ran, resumes)
        };
        assert!(check(625, 633, 0).is_ok());
        assert!(check(573, 633, 0).is_err());
        assert!(check(45, 64, 50).is_ok());
        assert!(check(37, 64, 50).is_err());
    }

    #[test]
    fn refuses_what_is_not_the_recording() {
        assert!(Sound::parse(&b"RIFF"[..]).is_err());
        let mut stereo = wav(&[], 0);
        stereo[22] = 2;
        assert!(Sound::parse(stereo.as_slice()).is_err());
    }
}
