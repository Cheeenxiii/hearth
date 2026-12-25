//! What the library allocates, freed when it is dropped.

use std::ffi::{CStr, c_int, c_void};
use std::ptr::{self, NonNull};
use std::sync::Arc;

use crate::library::{Buffer, CodecContext, Frame, Packet, SEARCH_CHILDREN};
use crate::{Error, Library, Result};

/// A reference to memory that the library counts the uses of.
pub struct OwnedBuffer {
    library: Arc<Library>,
    buffer: NonNull<Buffer>,
}

// SAFETY: the reference belongs to this value alone, and the uses are counted atomically.
unsafe impl Send for OwnedBuffer {}

impl OwnedBuffer {
    /// # Safety
    ///
    /// `buffer` is a reference of `library`'s that nothing else releases, or null, for which
    /// there was no memory.
    pub unsafe fn from_raw(library: &Arc<Library>, buffer: *mut Buffer) -> Result<Self> {
        Ok(Self {
            library: Arc::clone(library),
            buffer: NonNull::new(buffer).ok_or(Error::Memory)?,
        })
    }

    pub fn as_ptr(&self) -> *mut Buffer {
        self.buffer.as_ptr()
    }

    /// The start of the memory.
    pub fn data(&self) -> *mut c_void {
        // SAFETY: the buffer is valid as long as this value.
        unsafe { self.buffer.as_ref() }.data
    }

    pub fn library(&self) -> &Arc<Library> {
        &self.library
    }

    /// Another reference to the same memory.
    pub fn share(&self) -> Result<Self> {
        // SAFETY: the buffer is valid, and the new reference is this function's to give.
        unsafe {
            Self::from_raw(
                &self.library,
                (self.library.codecs.reference)(self.as_ptr()),
            )
        }
    }
}

impl Drop for OwnedBuffer {
    fn drop(&mut self) {
        let mut buffer = self.buffer.as_ptr();
        // SAFETY: the reference is this value's, and is released once.
        unsafe { (self.library.codecs.release)(&raw mut buffer) };
    }
}

/// A frame of the library's, with what it refers to.
pub struct OwnedFrame {
    library: Arc<Library>,
    frame: NonNull<Frame>,
}

// SAFETY: the frame belongs to this value alone, and what it refers to is counted atomically.
unsafe impl Send for OwnedFrame {}

impl OwnedFrame {
    pub fn new(library: &Arc<Library>) -> Result<Self> {
        // SAFETY: it has no conditions.
        let frame = unsafe { (library.codecs.new_frame)() };
        Ok(Self {
            library: Arc::clone(library),
            frame: NonNull::new(frame).ok_or(Error::Memory)?,
        })
    }

    pub fn as_ptr(&self) -> *mut Frame {
        self.frame.as_ptr()
    }

    pub fn library(&self) -> &Arc<Library> {
        &self.library
    }

    pub fn fields(&self) -> &Frame {
        // SAFETY: the frame is valid as long as this value, which nothing else writes to.
        unsafe { self.frame.as_ref() }
    }

    /// What the library reads of a frame. Each reference put in it is the frame's own.
    pub fn fields_mut(&mut self) -> &mut Frame {
        // SAFETY: as for reading, and this value is borrowed alone.
        unsafe { self.frame.as_mut() }
    }
}

impl Drop for OwnedFrame {
    fn drop(&mut self) {
        let mut frame = self.frame.as_ptr();
        // SAFETY: the frame is this value's, and is freed once.
        unsafe { (self.library.codecs.free_frame)(&raw mut frame) };
    }
}

/// An encoded picture.
pub struct OwnedPacket {
    library: Arc<Library>,
    packet: NonNull<Packet>,
}

impl OwnedPacket {
    /// An empty one, for an encoder to fill.
    pub fn new(library: &Arc<Library>) -> Result<Self> {
        // SAFETY: it has no conditions.
        let packet = unsafe { (library.codecs.new_packet)() };
        Ok(Self {
            library: Arc::clone(library),
            packet: NonNull::new(packet).ok_or(Error::Memory)?,
        })
    }

    /// A copy of `data`, with the room after it that a decoder reads past the end.
    pub fn copy(library: &Arc<Library>, data: &[u8]) -> Result<Self> {
        let length = c_int::try_from(data.len()).map_err(|_| Error::Memory)?;
        let this = Self::new(library)?;
        // SAFETY: the packet is empty; once filled, it has `length` bytes to write.
        unsafe {
            library.check((library.codecs.fill_packet)(this.as_ptr(), length))?;
            ptr::copy_nonoverlapping(data.as_ptr(), this.packet.as_ref().data, data.len());
        }
        Ok(this)
    }

    pub fn as_ptr(&self) -> *mut Packet {
        self.packet.as_ptr()
    }

    pub fn fields(&self) -> &Packet {
        // SAFETY: the packet is valid as long as this value.
        unsafe { self.packet.as_ref() }
    }

    pub fn data(&self) -> &[u8] {
        let packet = self.fields();
        if packet.data.is_null() {
            return &[];
        }
        let length = usize::try_from(packet.size).unwrap_or(0);
        // SAFETY: a packet that has data has that much of it, for as long as this value.
        unsafe { std::slice::from_raw_parts(packet.data, length) }
    }
}

impl Drop for OwnedPacket {
    fn drop(&mut self) {
        let mut packet = self.packet.as_ptr();
        // SAFETY: the packet is this value's, and is freed once.
        unsafe { (self.library.codecs.free_packet)(&raw mut packet) };
    }
}

/// A decoder or an encoder.
pub struct Context {
    library: Arc<Library>,
    codec: *const c_void,
    context: NonNull<CodecContext>,
}

// SAFETY: the context belongs to this value alone, and the library has no thread in mind.
unsafe impl Send for Context {}

impl Context {
    pub fn decoder(library: &Arc<Library>, name: &CStr) -> Result<Self> {
        // SAFETY: the name is a C string.
        let codec = unsafe { (library.codecs.find_decoder)(name.as_ptr()) };
        Self::new(library, codec)
    }

    pub fn encoder(library: &Arc<Library>, name: &CStr) -> Result<Self> {
        // SAFETY: the name is a C string.
        let codec = unsafe { (library.codecs.find_encoder)(name.as_ptr()) };
        Self::new(library, codec)
    }

    /// `codec` is one of the library's, which lives as long as it, or null.
    fn new(library: &Arc<Library>, codec: *const c_void) -> Result<Self> {
        // SAFETY: the library accepts null too.
        let context = unsafe { (library.codecs.new_context)(codec) };
        Ok(Self {
            library: Arc::clone(library),
            codec,
            context: NonNull::new(context).ok_or(Error::Memory)?,
        })
    }

    pub fn as_ptr(&self) -> *mut CodecContext {
        self.context.as_ptr()
    }

    /// Sets an option of the codec, or of all of them.
    pub fn set(&mut self, name: &CStr, value: &CStr) -> Result<()> {
        // SAFETY: the context starts with its class, as the options need, and both texts are
        // C strings that the library copies.
        self.library.check(unsafe {
            (self.library.codecs.set_option)(
                self.as_ptr().cast(),
                name.as_ptr(),
                value.as_ptr(),
                SEARCH_CHILDREN,
            )
        })
    }

    /// Opens it, once its options are set.
    pub fn open(&mut self) -> Result<()> {
        // SAFETY: the context was made for this codec, and no option is left to give.
        self.library.check(unsafe {
            (self.library.codecs.open)(self.as_ptr(), self.codec, ptr::null_mut())
        })
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        let mut context = self.context.as_ptr();
        // SAFETY: the context is this value's, and is freed once.
        unsafe { (self.library.codecs.free_context)(&raw mut context) };
    }
}
