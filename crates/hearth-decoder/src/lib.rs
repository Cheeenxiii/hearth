//! Decodes the pictures that a computer sends, one at a time and as soon as they come
//! ([ADR 0066](../../../docs/adr/0066-games-of-a-computer.md)). A GPU leaves them in its own
//! memory, where the engine draws them from.
#![allow(unsafe_code)]

mod gpu;
mod library;
mod picture;

use std::ffi::{CStr, c_int};
use std::ptr::{self, NonNull};
use std::sync::Arc;

pub use gpu::Gpu;
pub use library::{Library, PATH};
pub use picture::{GpuLayer, GpuPlane, MemoryPlane, Picture, Planes};

use library::{AGAIN, Context, NOT_IMPLEMENTED, Packet};
use picture::OwnedFrame;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot load the decoder: {0}")]
    Library(#[from] libloading::Error),
    /// In the words of libavcodec.
    #[error("the decoder failed: {0}")]
    Failed(String),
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
    #[error("there is no memory left for a picture")]
    Memory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    H264,
    Hevc,
    Av1,
}

impl Codec {
    fn name(self) -> &'static CStr {
        match self {
            Self::H264 => c"h264",
            Self::Hevc => c"hevc",
            Self::Av1 => c"av1",
        }
    }
}

/// Decodes one stream.
pub struct Decoder {
    library: Arc<Library>,
    context: NonNull<Context>,
    on_gpu: bool,
}

// SAFETY: the context belongs to this value alone, and the library has no thread in mind.
unsafe impl Send for Decoder {}

impl Decoder {
    /// Decodes with `gpu`, or on the processor, which does not do AV1.
    pub fn new(library: &Arc<Library>, codec: Codec, gpu: Option<&Gpu>) -> Result<Self> {
        if gpu.is_none() && codec == Codec::Av1 {
            return Err(Error::NotOnGpu);
        }
        let codecs = &library.codecs;
        // SAFETY: the name is a C string, and the library's own decoders live as long as it.
        let decoder = unsafe { (codecs.find_decoder)(codec.name().as_ptr()) };
        // SAFETY: `decoder` is one of the library's, or null, which it accepts.
        let context = unsafe { (codecs.new_context)(decoder) };
        let context = NonNull::new(context).ok_or(Error::Memory)?;
        // From here on, dropping it frees the context.
        let this = Self {
            library: Arc::clone(library),
            context,
            on_gpu: gpu.is_some(),
        };
        // Reports the damage that it finds. It finds none in a picture of H.264 in several
        // slices: that pictures come whole is the work of the protocol.
        this.set(c"err_detect", c"+explode")?;
        // The processor shares out the slices of one picture rather than several pictures,
        // which would each wait for the next.
        this.set(c"thread_type", c"slice")?;
        this.set(c"threads", c"auto")?;
        if let Some(gpu) = gpu {
            // SAFETY: both are valid, and the context takes a reference of its own.
            library.check(unsafe { (codecs.set_device)(context.as_ptr(), gpu.device()) })?;
        }
        // SAFETY: the context was made for this decoder, and no option is left to give.
        library.check(unsafe { (codecs.open)(context.as_ptr(), decoder, ptr::null_mut()) })?;
        Ok(this)
    }

    fn set(&self, name: &CStr, value: &CStr) -> Result<()> {
        // SAFETY: the context starts with its class, as the options need, and both texts are
        // C strings that the library copies.
        self.library.check(unsafe {
            (self.library.codecs.set_option)(
                self.context.as_ptr(),
                name.as_ptr(),
                value.as_ptr(),
                0,
            )
        })
    }

    /// Decodes one picture as it was encoded. After an error, but for
    /// [`Error::NotOnGpu`], the next one has to be whole.
    pub fn decode(&mut self, data: &[u8]) -> Result<Picture> {
        let packet = OwnedPacket::new(&self.library, data)?;
        let codecs = &self.library.codecs;
        // SAFETY: the context is open, and it takes a reference of its own to the packet.
        self.check(unsafe { (codecs.send)(self.context.as_ptr(), packet.packet.as_ptr()) })?;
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
        self.library.check(status)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let mut context = self.context.as_ptr();
        // SAFETY: the context is this value's, and is freed once.
        unsafe { (self.library.codecs.free_context)(&raw mut context) };
    }
}

/// A copy of an encoded picture, with the room after it that the decoder reads past the end.
struct OwnedPacket<'a> {
    library: &'a Library,
    packet: NonNull<Packet>,
}

impl<'a> OwnedPacket<'a> {
    fn new(library: &'a Library, data: &[u8]) -> Result<Self> {
        let length = c_int::try_from(data.len()).map_err(|_| Error::Memory)?;
        // SAFETY: it has no conditions.
        let packet = unsafe { (library.codecs.new_packet)() };
        let packet = NonNull::new(packet).ok_or(Error::Memory)?;
        let this = Self { library, packet };
        // SAFETY: the packet is empty; once filled, it has `length` bytes to write.
        unsafe {
            library.check((library.codecs.fill_packet)(packet.as_ptr(), length))?;
            ptr::copy_nonoverlapping(data.as_ptr(), packet.as_ref().data, data.len());
        }
        Ok(this)
    }
}

impl Drop for OwnedPacket<'_> {
    fn drop(&mut self) {
        let mut packet = self.packet.as_ptr();
        // SAFETY: the packet is this value's, and is freed once.
        unsafe { (self.library.codecs.free_packet)(&raw mut packet) };
    }
}
