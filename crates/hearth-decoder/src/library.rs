//! Hearth's build of libavcodec, and the part of libva that tells what a GPU decodes.
//!
//! The declarations are what Hearth uses of their headers, at the commit of
//! `libraries/libavcodec/recipe.toml` for the first. A structure that the library makes is
//! declared up to the last field that is read.

use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::path::Path;

use crate::{Error, Result};

/// Where the image has it.
pub const PATH: &str = "/usr/lib/hearth/libavcodec.so";

const LIBVA: &str = "libva.so.2";

/// `AVERROR(EAGAIN)`: the decoder needs more before it gives a picture.
pub const AGAIN: c_int = -11;
/// `AVERROR(ENOSYS)`: the GPU refuses a stream that the processor does not decode either.
pub const NOT_IMPLEMENTED: c_int = -38;
pub const MAP_READ: c_int = 1;
/// `AV_NUM_DATA_POINTERS`.
const PLANES: usize = 8;
/// `AV_DRM_MAX_PLANES`.
const DRM_PLANES: usize = 4;

pub const VA_SUCCESS: c_int = 0;
pub const VA_ENTRYPOINT_VLD: c_int = 1;
pub const VA_MAX_PICTURE_WIDTH: c_int = 18;
pub const VA_MAX_PICTURE_HEIGHT: c_int = 19;
pub const VA_ATTRIBUTE_NOT_SUPPORTED: c_uint = 0x8000_0000;

#[repr(C)]
pub struct Buffer {
    _buffer: *mut c_void,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct DeviceContext {
    _class: *const c_void,
    _type: c_int,
    /// For VA-API, a structure that the display is the first field of.
    pub specific: *const *mut c_void,
}

#[repr(C)]
pub struct Frame {
    pub data: [*mut u8; PLANES],
    pub line_size: [c_int; PLANES],
    _extended_data: *mut *mut u8,
    pub width: c_int,
    pub height: c_int,
    _samples: c_int,
    pub format: c_int,
}

#[repr(C)]
pub struct Packet {
    _buffer: *mut Buffer,
    _presentation_time: i64,
    _decoding_time: i64,
    pub data: *mut u8,
}

#[repr(C)]
pub struct DrmObject {
    pub fd: c_int,
    _size: usize,
    pub modifier: u64,
}

#[repr(C)]
pub struct DrmPlane {
    pub object: c_int,
    pub offset: isize,
    pub pitch: isize,
}

#[repr(C)]
pub struct DrmLayer {
    pub format: u32,
    pub plane_count: c_int,
    pub planes: [DrmPlane; DRM_PLANES],
}

#[repr(C)]
pub struct DrmFrame {
    pub object_count: c_int,
    pub objects: [DrmObject; DRM_PLANES],
    pub layer_count: c_int,
    pub layers: [DrmLayer; DRM_PLANES],
}

/// `AVCodecContext`, which the library alone reads and writes.
pub enum Context {}

#[repr(C)]
pub struct VaAttribute {
    pub kind: c_int,
    pub value: c_uint,
}

/// Declares a structure of the functions of a library, and what finds them in it.
macro_rules! functions {
    ($name:ident { $($field:ident = $symbol:literal: fn($($argument:ty),*) $(-> $result:ty)?,)* }) => {
        pub struct $name {
            $(pub $field: unsafe extern "C" fn($($argument),*) $(-> $result)?,)*
            /// Last: the functions above are in it.
            _library: libloading::Library,
        }

        impl $name {
            /// # Safety
            ///
            /// `library` must have these functions, as they are declared here.
            unsafe fn find(library: libloading::Library) -> Result<Self> {
                // SAFETY: the caller's.
                unsafe {
                    Ok(Self {
                        $($field: *library.get($symbol)?,)*
                        _library: library,
                    })
                }
            }
        }
    };
}

functions!(Codecs {
    find_decoder = c"avcodec_find_decoder_by_name": fn(*const c_char) -> *const c_void,
    new_context = c"avcodec_alloc_context3": fn(*const c_void) -> *mut Context,
    free_context = c"avcodec_free_context": fn(*mut *mut Context),
    set_device = c"avcodec_set_hw_device": fn(*mut Context, *const Buffer) -> c_int,
    set_option = c"av_opt_set": fn(*mut Context, *const c_char, *const c_char, c_int) -> c_int,
    open = c"avcodec_open2": fn(*mut Context, *const c_void, *mut *mut c_void) -> c_int,
    send = c"avcodec_send_packet": fn(*mut Context, *const Packet) -> c_int,
    receive = c"avcodec_receive_frame": fn(*mut Context, *mut Frame) -> c_int,
    new_packet = c"av_packet_alloc": fn() -> *mut Packet,
    fill_packet = c"av_new_packet": fn(*mut Packet, c_int) -> c_int,
    free_packet = c"av_packet_free": fn(*mut *mut Packet),
    new_frame = c"av_frame_alloc": fn() -> *mut Frame,
    free_frame = c"av_frame_free": fn(*mut *mut Frame),
    map_frame = c"av_hwframe_map": fn(*mut Frame, *const Frame, c_int) -> c_int,
    format = c"av_get_pix_fmt": fn(*const c_char) -> c_int,
    device_type = c"av_hwdevice_find_type_by_name": fn(*const c_char) -> c_int,
    open_device = c"av_hwdevice_ctx_create":
        fn(*mut *mut Buffer, c_int, *const c_char, *mut c_void, c_int) -> c_int,
    release = c"av_buffer_unref": fn(*mut *mut Buffer),
    describe = c"av_strerror": fn(c_int, *mut c_char, usize) -> c_int,
});

functions!(Va {
    entrypoint_count = c"vaMaxNumEntrypoints": fn(*mut c_void) -> c_int,
    entrypoints = c"vaQueryConfigEntrypoints":
        fn(*mut c_void, c_int, *mut c_int, *mut c_int) -> c_int,
    attributes = c"vaGetConfigAttributes":
        fn(*mut c_void, c_int, c_int, *mut VaAttribute, c_int) -> c_int,
});

/// The two libraries. The first writes its log on the standard error.
pub struct Library {
    pub(crate) codecs: Codecs,
    pub(crate) va: Va,
}

impl Library {
    pub fn load(path: &Path) -> Result<Self> {
        // SAFETY: the first is Hearth's own build and the second a library of the system that
        // the first is linked against. What they run when loaded has no conditions, and the
        // declarations are those of their headers.
        unsafe {
            Ok(Self {
                codecs: Codecs::find(libloading::Library::new(path)?)?,
                va: Va::find(libloading::Library::new(LIBVA)?)?,
            })
        }
    }

    /// Fails with the library's words for `status` when it is negative.
    pub(crate) fn check(&self, status: c_int) -> Result<()> {
        if status >= 0 {
            return Ok(());
        }
        let mut words = [0; 128];
        // SAFETY: the library ends what it writes in the array, for a code unknown to it too.
        let words = unsafe {
            (self.codecs.describe)(status, words.as_mut_ptr(), words.len());
            CStr::from_ptr(words.as_ptr())
        };
        Err(Error::Failed(words.to_string_lossy().into_owned()))
    }
}
