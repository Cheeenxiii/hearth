//! The sound of a game as Opus packets, for another screen (`docs/adr/0092-play-on-another-screen.md`):
//! stereo at 48 kHz, in packets of 5 or 10 ms, in the mode of Opus with the least delay.
//!
//! That mode has only the part of Opus made for music (CELT). Its correction of errors inside
//! the packets (in-band FEC) is in the other part, made for speech, which needs 10 ms and
//! another 4 ms of delay: here it would be accepted and do nothing. A packet that is lost is
//! [concealed](Decoder::conceal), and one that must not be lost is sent twice, by whoever sends
//! it.

use opusic_c::{Application, Bitrate, Channels, ErrorCode, SampleRate};

/// Frames in a second.
pub const RATE: usize = 48_000;
/// Samples in a frame: left, then right.
pub const CHANNELS: usize = 2;
/// Frames by which the decoded sound is later than what was encoded: 2.5 ms, besides the length
/// of a packet.
pub const DELAY: usize = RATE / 400;

/// The longest packet of Opus with one frame of its own, in bytes (RFC 6716, 3.2.1).
const LONGEST: usize = 1275;
/// The most that a packet can hold: 120 ms.
const MOST_FRAMES: usize = RATE * 120 / 1000;
/// How long libopus takes to fade out after a loss: 80 ms. From 100 ms on
/// it makes a noise that does not end, meant for the pauses of a call.
const FADED: usize = RATE * 80 / 1000;

pub type Result<T> = std::result::Result<T, Error>;

/// In the words of libopus.
#[derive(Debug, thiserror::Error)]
#[error("Opus: {}", .0.message())]
pub struct Error(ErrorCode);

impl From<ErrorCode> for Error {
    fn from(error: ErrorCode) -> Self {
        Self(error)
    }
}

/// How much sound a packet holds. The shorter, the sooner it leaves, for more packets and a
/// little more data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Length {
    Ms5,
    Ms10,
}

impl Length {
    pub const fn frames(self) -> usize {
        match self {
            Self::Ms5 => RATE / 200,
            Self::Ms10 => RATE / 100,
        }
    }
}

/// Encodes one stream, whatever the length of the blocks that it comes in.
pub struct Encoder {
    encoder: opusic_c::Encoder,
    length: Length,
    waiting: Vec<f32>,
    packet: [u8; LONGEST],
}

impl Encoder {
    /// `rate` is in bits a second, on average.
    pub fn new(length: Length, rate: u32) -> Result<Self> {
        let mut encoder =
            opusic_c::Encoder::new(Channels::Stereo, SampleRate::Hz48000, Application::LowDelay)?;
        encoder.set_bitrate(Bitrate::Value(rate))?;
        Ok(Self {
            encoder,
            length,
            waiting: Vec::new(),
            packet: [0; LONGEST],
        })
    }

    pub fn set_rate(&mut self, rate: u32) -> Result<()> {
        Ok(self.encoder.set_bitrate(Bitrate::Value(rate))?)
    }

    /// The share of the packets that the network loses, in percent. The more, the less each
    /// packet counts on the one before, and the sooner the sound is right again after a loss.
    pub fn set_loss(&mut self, percent: u8) -> Result<()> {
        Ok(self.encoder.set_packet_loss(percent.min(100))?)
    }

    /// Adds sound to encode: left and right in turn, from -1 to 1.
    pub fn push(&mut self, samples: &[f32]) {
        self.waiting.extend_from_slice(samples);
    }

    /// The frames that are not in a packet yet. The next packet begins that long before what is
    /// pushed next.
    pub fn waiting(&self) -> usize {
        self.waiting.len() / CHANNELS
    }

    /// The next packet, once there is enough sound for one.
    pub fn packet(&mut self) -> Result<Option<&[u8]>> {
        let samples = self.length.frames() * CHANNELS;
        if self.waiting.len() < samples {
            return Ok(None);
        }
        let written = self
            .encoder
            .encode_float_to_slice(&self.waiting[..samples], &mut self.packet);
        self.waiting.drain(..samples);
        Ok(Some(&self.packet[..written?]))
    }

    /// Forgets what is waiting, when what comes next does not follow it.
    pub fn clear(&mut self) {
        self.waiting.clear();
    }
}

/// Decodes one stream.
pub struct Decoder {
    decoder: opusic_c::Decoder,
    samples: Vec<f32>,
    /// The frames of the last packet.
    last: usize,
    /// The frames concealed since.
    concealed: usize,
}

impl Decoder {
    pub fn new() -> Result<Self> {
        Ok(Self {
            decoder: opusic_c::Decoder::new(Channels::Stereo, SampleRate::Hz48000)?,
            samples: vec![0.0; MOST_FRAMES * CHANNELS],
            last: Length::Ms5.frames(),
            concealed: 0,
        })
    }

    /// The sound of the next packet, of any length and mode of Opus.
    pub fn decode(&mut self, packet: &[u8]) -> Result<&[f32]> {
        if packet.is_empty() {
            // libopus takes it for a loss.
            return Err(ErrorCode::InvalidPacket.into());
        }
        self.last = self
            .decoder
            .decode_float_to_slice(packet, &mut self.samples, false)?;
        self.concealed = 0;
        Ok(&self.samples[..self.last * CHANNELS])
    }

    /// What stands for a packet that did not come, as long as the last one: the sound goes on
    /// from it, and fades out to silence if more are missing.
    pub fn conceal(&mut self) -> Result<&[f32]> {
        let samples = &mut self.samples[..self.last * CHANNELS];
        if self.concealed < FADED {
            self.decoder.decode_float_to_slice(&[], samples, false)?;
            self.concealed += self.last;
        } else {
            samples.fill(0.0);
        }
        Ok(samples)
    }
}
