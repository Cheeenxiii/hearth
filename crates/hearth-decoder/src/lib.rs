//! Decodes the pictures that a computer sends, one at a time and as soon as they come
//! ([ADR 0066](../../../docs/adr/0066-games-of-a-computer.md)). A GPU leaves them in its own
//! memory, where the engine draws them from.
#![allow(unsafe_code)]

mod picture;

use std::ffi::c_int;
use std::sync::Arc;

pub use hearth_ffmpeg::{Codec, Gpu, Library, PATH};
pub use picture::{GpuLayer, GpuPlane, MemoryPlane, Picture, Planes};

use hearth_ffmpeg::library::{AGAIN, NOT_IMPLEMENTED};
use hearth_ffmpeg::{Context, OwnedFrame, OwnedPacket};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Ffmpeg(#[from] hearth_ffmpeg::Error),
    #[error("a decoded picture is in the unknown format {0}")]
    Format(i32),
    /// The stream leaves out what this one is drawn from.
    #[error("no picture came out of the decoder")]
    NoPicture,
    /// It never will: only another decoder, or another stream, helps.
    #[error("the GPU does not decode this stream")]
    NotOnGpu,
    #[error("the GPU describes its picture in a way that does not hold together")]
    Layers,
}

/// Decodes one stream.
pub struct Decoder {
    library: Arc<Library>,
    context: Context,
    on_gpu: bool,
}

impl Decoder {
    /// Decodes with `gpu`, or on the processor, which does not do AV1.
    pub fn new(library: &Arc<Library>, codec: Codec, gpu: Option<&Gpu>) -> Result<Self> {
        if gpu.is_none() && codec == Codec::Av1 {
            return Err(Error::NotOnGpu);
        }
        let mut context = Context::decoder(library, codec.decoder())?;
        // Reports the damage that it finds. It finds none in a picture of H.264 in several
        // slices: that pictures come whole is the work of the protocol.
        context.set(c"err_detect", c"+explode")?;
        // The processor shares out the slices of one picture rather than several pictures,
        // which would each wait for the next.
        context.set(c"thread_type", c"slice")?;
        context.set(c"threads", c"auto")?;
        if let Some(gpu) = gpu {
            // SAFETY: both are valid, and the context takes a reference of its own.
            library.check(unsafe {
                (library.codecs.set_device)(context.as_ptr(), gpu.device().as_ptr())
            })?;
        }
        context.open()?;
        Ok(Self {
            library: Arc::clone(library),
            context,
            on_gpu: gpu.is_some(),
        })
    }

    /// Decodes one picture as it was encoded. After an error, but for
    /// [`Error::NotOnGpu`], the next one has to be whole.
    pub fn decode(&mut self, data: &[u8]) -> Result<Picture> {
        let packet = OwnedPacket::copy(&self.library, data)?;
        let codecs = &self.library.codecs;
        // SAFETY: the context is open, and it takes a reference of its own to the packet.
        self.check(unsafe { (codecs.send)(self.context.as_ptr(), packet.as_ptr()) })?;
        let mut newest = None;
        loop {
            let frame = OwnedFrame::new(&self.library)?;
            // SAFETY: the context is open and the frame empty.
            let status = unsafe { (codecs.receive)(self.context.as_ptr(), frame.as_ptr()) };
            if status == AGAIN {
                break;
            }
            self.check(status)?;
            newest = Some(frame);
        }
        Picture::new(newest.ok_or(Error::NoPicture)?, self.on_gpu)
    }

    fn check(&self, status: c_int) -> Result<()> {
        if status == NOT_IMPLEMENTED {
            return Err(Error::NotOnGpu);
        }
        Ok(self.library.check(status)?)
    }
}
