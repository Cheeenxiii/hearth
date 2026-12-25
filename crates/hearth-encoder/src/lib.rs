//! Encodes the pictures of a game, one at a time: each one that goes in comes out before the
//! next, for another screen that waits for it, or for a clip
//! ([ADR 0092](../../../docs/adr/0092-play-on-another-screen.md)).
//!
//! The stream is what every browser decodes when it is H.264: the constrained baseline
//! profile. In every codec, no picture refers to a later one, nor past a key one. The colours
//! are those of BT.709 in the narrow range at every size, with half of the colour samples each
//! way, at the left one of the two pixels that they are for. The stream says so, but a decoder
//! that does not read it has to know: many take BT.601 for small pictures.

mod convert;
mod gpu;
mod parameters;
mod processor;

use std::os::fd::BorrowedFd;
use std::time::{Duration, Instant};

pub use hearth_ffmpeg::{Codec, Encoding, Gpu, Library, PATH};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Ffmpeg(#[from] hearth_ffmpeg::Error),
    /// By its number, as OpenH264 has no words.
    #[error("OpenH264 failed: {0}")]
    OpenH264(i32),
    /// Odd, empty, or larger than what encodes takes.
    #[error("pictures of {0}x{1} cannot be encoded")]
    Size(u32, u32),
    /// Only a GPU helps.
    #[error("the processor does not encode this")]
    NotOnProcessor,
    #[error("the GPU does not encode this")]
    NotOnGpu,
    /// Too short for its picture, or in an unknown format.
    #[error("the source is not a picture that can be read")]
    Source,
    #[error("no picture came out of the encoder")]
    NoPicture,
}

/// What a stream is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub codec: Codec,
    /// Width and height, both even: a colour sample is for two pixels each way.
    pub size: (u32, u32),
    /// Pictures a second, at most: the bits are shared out for that many.
    pub rate: u32,
    /// Bits a second.
    pub bit_rate: u32,
    pub keys: Keys,
}

/// When a picture is a key one, drawn from itself alone, besides the first and those that
/// [`Encoder::encode`] is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keys {
    /// Never: each one costs many times the bits of another.
    OnDemand,
    /// Once this long has passed since the last, by the time of the pictures.
    Every(Duration),
}

/// A picture to encode, of the size of the settings.
#[derive(Clone, Copy)]
pub enum Source<'a> {
    /// B, G, R and an ignored byte for each pixel, line after line.
    Memory {
        /// Up to the last pixel of the last line, at least.
        pixels: &'a [u8],
        /// Bytes from the start of a line to that of the next one.
        pitch: usize,
    },
    /// Pixels in the memory of a GPU, for the encoder of one.
    Gpu(GpuSource<'a>),
}

#[derive(Clone, Copy)]
pub struct GpuSource<'a> {
    /// A dmabuf. What draws in it has finished, or left its fence there; the encoder has read
    /// it when [`Encoder::encode`] returns.
    pub buffer: BorrowedFd<'a>,
    /// `DRM_FORMAT_*`, of 8 bits for each of red, green and blue.
    pub format: u32,
    pub modifier: u64,
    /// Up to four: the pixels, and what the GPU needs to read them when it compressed them.
    pub planes: &'a [GpuPlane],
}

#[derive(Clone, Copy, Debug)]
pub struct GpuPlane {
    pub offset: u32,
    pub pitch: u32,
}

/// An encoded picture.
#[derive(Clone, Debug)]
pub struct Encoded {
    /// In the format of Annex B, or that of a stream of AV1 (`Section 5` of its specification).
    pub data: Vec<u8>,
    /// Whether it is drawn from itself alone, with its parameters in `data`.
    pub key: bool,
    /// As it was given.
    pub time: Duration,
    /// How long the encoding took.
    pub took: Duration,
}

/// Encodes one stream.
pub struct Encoder {
    settings: Settings,
    backend: Backend,
    last_key: Option<Duration>,
    parameters: Vec<u8>,
}

enum Backend {
    Processor(Box<processor::Processor>),
    Gpu(gpu::GpuEncoder),
}

impl Encoder {
    /// Encodes with `gpu`, or on the processor, which does H.264 alone, up to 3840x2160 and
    /// 60 pictures a second.
    pub fn new(settings: &Settings, gpu: Option<&Gpu>) -> Result<Self> {
        let (width, height) = settings.size;
        if width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 {
            return Err(Error::Size(width, height));
        }
        let backend = match gpu {
            Some(gpu) => Backend::Gpu(gpu::GpuEncoder::new(settings, gpu)?),
            None => Backend::Processor(Box::new(processor::Processor::new(settings)?)),
        };
        Ok(Self {
            settings: *settings,
            backend,
            last_key: None,
            parameters: Vec::new(),
        })
    }

    /// Encodes the picture that was on the screen at `time`, of the monotonic clock, as a key
    /// one if `key` says so or the settings do.
    pub fn encode(&mut self, source: &Source<'_>, time: Duration, key: bool) -> Result<Encoded> {
        let start = Instant::now();
        if let Source::Memory { pixels, pitch } = *source
            && !holds(pixels, pitch, self.settings.size)
        {
            return Err(Error::Source);
        }
        let key = key || self.is_key_due(time);
        let (data, key) = match &mut self.backend {
            Backend::Processor(processor) => processor.encode(source, time, key)?,
            Backend::Gpu(gpu) => gpu.encode(source, key)?,
        };
        if key {
            self.last_key = Some(time);
            self.parameters = parameters::of(self.settings.codec, &data);
        }
        Ok(Encoded {
            data,
            key,
            time,
            took: start.elapsed(),
        })
    }

    fn is_key_due(&self, time: Duration) -> bool {
        match (self.last_key, self.settings.keys) {
            (None, _) => true,
            (Some(_), Keys::OnDemand) => false,
            (Some(last), Keys::Every(interval)) => time.saturating_sub(last) >= interval,
        }
    }

    /// What a decoder needs before the pictures, as a file keeps it apart from them: the
    /// parameter sets of the last key picture, in the same format, such as the SPS and the PPS
    /// of H.264. Empty before the first picture.
    pub fn parameters(&self) -> &[u8] {
        &self.parameters
    }

    /// Changes the bits a second from the next picture on. The processor goes on with the
    /// stream, but for a rate that its level does not allow. The GPU starts it again, with a
    /// key picture.
    pub fn set_bit_rate(&mut self, bit_rate: u32) -> Result<()> {
        match &mut self.backend {
            Backend::Processor(processor) => processor.set_bit_rate(bit_rate)?,
            Backend::Gpu(gpu) => gpu.set_bit_rate(bit_rate),
        }
        self.settings.bit_rate = bit_rate;
        Ok(())
    }
}

/// Whether `pixels` has a whole picture of `size`, in lines of `pitch` bytes.
fn holds(pixels: &[u8], pitch: usize, (width, height): (u32, u32)) -> bool {
    let line = 4 * width as usize;
    let before = pitch.checked_mul(height as usize - 1);
    let length = before.and_then(|before| before.checked_add(line));
    pitch >= line && length.is_some_and(|length| pixels.len() >= length)
}
