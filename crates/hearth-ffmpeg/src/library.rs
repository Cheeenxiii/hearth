//! The functions of Hearth's build of FFmpeg, and the part of libva that tells what a GPU
//! decodes and encodes.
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

/// `AVERROR(EAGAIN)`: more has to go in before anything comes out.
pub const AGAIN: c_int = -11;
/// `AVERROR(ENOSYS)`: the GPU refuses a stream that the processor does not decode either.
pub const NOT_IMPLEMENTED: c_int = -38;
/// `AV_HWFRAME_MAP_READ`.
pub const MAP_READ: c_int = 1;
/// `AV_HWFRAME_MAP_DIRECT`: fails rather than copy.
pub const MAP_DIRECT: c_int = 8;
/// `AV_OPT_SEARCH_CHILDREN`: finds the options of the codec itself.
pub(crate) const SEARCH_CHILDREN: c_int = 1;
/// `AV_PICTURE_TYPE_I`: asks for a key picture.
pub const PICTURE_KEY: c_int = 1;
/// `AV_PKT_FLAG_KEY`.
pub const PACKET_KEY: c_int = 1;
/// `AVCOL_RANGE_JPEG`.
pub const RANGE_FULL: c_int = 2;
/// `AVCOL_PRI_BT709` and `AVCOL_TRC_BT709`.
pub const BT709: c_int = 1;
/// `AVCOL_SPC_RGB`.
pub const SPACE_RGB: c_int = 0;
/// `AV_NUM_DATA_POINTERS`.
const PLANES: usize = 8;
/// `AV_DRM_MAX_PLANES`.
pub const DRM_PLANES: usize = 4;

pub(crate) const VA_SUCCESS: c_int = 0;
pub(crate) const VA_ENTRYPOINT_VLD: c_int = 1;
pub(crate) const VA_ENTRYPOINT_ENC_SLICE: c_int = 6;
pub(crate) const VA_ENTRYPOINT_ENC_SLICE_LP: c_int = 8;
pub(crate) const VA_MAX_PICTURE_WIDTH: c_int = 18;
pub(crate) const VA_MAX_PICTURE_HEIGHT: c_int = 19;
pub(crate) const VA_ATTRIBUTE_NOT_SUPPORTED: c_uint = 0x8000_0000;

#[repr(C)]
pub struct Buffer {
    _buffer: *mut c_void,
    pub data: *mut c_void,
}

#[repr(C)]
pub(crate) struct DeviceContext {
    _class: *const c_void,
    _type: c_int,
    /// For VA-API, a structure that the display is the first field of.
    pub specific: *const *mut c_void,
}

/// `AVHWFramesContext`: what the pictures of a pool on a GPU are.
#[repr(C)]
pub struct Frames {
    _class: *const c_void,
    _device: *mut Buffer,
    _device_context: *mut c_void,
    _specific: *mut c_void,
    _free: *const c_void,
    _opaque: *mut c_void,
    _pool: *mut c_void,
    _initial_size: c_int,
    /// Of the frames, on the GPU.
    pub format: c_int,
    /// Of the samples in them.
    pub samples: c_int,
    pub width: c_int,
    pub height: c_int,
}

#[repr(C)]
pub struct Rational {
    pub numerator: c_int,
    pub denominator: c_int,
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
    pub kind: c_int,
    _aspect_ratio: Rational,
    pub presentation_time: i64,
    _decoding_time: i64,
    _time_base: Rational,
    _quality: c_int,
    _opaque: *mut c_void,
    _repeat: c_int,
    _sample_rate: c_int,
    pub buffers: [*mut Buffer; PLANES],
    _extended_buffers: *mut *mut Buffer,
    _extended_buffer_count: c_int,
    _side_data: *mut c_void,
    _side_data_count: c_int,
    _flags: c_int,
    pub range: c_int,
    pub primaries: c_int,
    pub transfer: c_int,
    pub space: c_int,
    _chroma_location: c_int,
    _best_effort_time: i64,
    _metadata: *mut c_void,
    _decode_errors: c_int,
    /// The pool of a frame on a GPU, which is a buffer of [`Frames`].
    pub frames: *mut Buffer,
}

#[repr(C)]
pub struct Packet {
    _buffer: *mut Buffer,
    _presentation_time: i64,
    _decoding_time: i64,
    pub data: *mut u8,
    pub size: c_int,
    _stream: c_int,
    pub flags: c_int,
}

/// `AVBufferSrcParameters`.
#[repr(C)]
pub struct SourceParameters {
    pub format: c_int,
    pub time_base: Rational,
    pub width: c_int,
    pub height: c_int,
    _aspect_ratio: Rational,
    _rate: Rational,
    pub frames: *mut Buffer,
    _sample_rate: c_int,
    /// `AVChannelLayout`.
    _channels: [u64; 3],
    pub space: c_int,
    pub range: c_int,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct DrmObject {
    pub fd: c_int,
    /// Zero when it is not known.
    pub size: usize,
    pub modifier: u64,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct DrmPlane {
    pub object: c_int,
    pub offset: isize,
    pub pitch: isize,
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct DrmLayer {
    pub format: u32,
    pub plane_count: c_int,
    pub planes: [DrmPlane; DRM_PLANES],
}

/// `AVDRMFrameDescriptor`.
#[repr(C)]
pub struct DrmFrame {
    pub object_count: c_int,
    pub objects: [DrmObject; DRM_PLANES],
    pub layer_count: c_int,
    pub layers: [DrmLayer; DRM_PLANES],
}

/// `AVCodecContext`, which the library alone reads and writes.
pub enum CodecContext {}

/// `AVFilterGraph`, `AVFilterContext` and `AVFilter`, as the first.
pub enum Graph {}
pub enum Filter {}
pub enum FilterKind {}

#[repr(C)]
pub(crate) struct VaAttribute {
    pub kind: c_int,
    pub value: c_uint,
}

/// Declares a structure of the functions of a library, and what finds them in it.
macro_rules! functions {
    ($visibility:vis $name:ident { $($field:ident = $symbol:literal: fn($($argument:ty),*) $(-> $result:ty)?,)* }) => {
        $visibility struct $name {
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

functions!(pub Codecs {
    find_decoder = c"avcodec_find_decoder_by_name": fn(*const c_char) -> *const c_void,
    find_encoder = c"avcodec_find_encoder_by_name": fn(*const c_char) -> *const c_void,
    new_context = c"avcodec_alloc_context3": fn(*const c_void) -> *mut CodecContext,
    free_context = c"avcodec_free_context": fn(*mut *mut CodecContext),
    set_device = c"avcodec_set_hw_device": fn(*mut CodecContext, *const Buffer) -> c_int,
    set_input = c"avcodec_set_hw_input": fn(*mut CodecContext, *const Buffer, c_int) -> c_int,
    set_option = c"av_opt_set": fn(*mut c_void, *const c_char, *const c_char, c_int) -> c_int,
    open = c"avcodec_open2": fn(*mut CodecContext, *const c_void, *mut *mut c_void) -> c_int,
    send = c"avcodec_send_packet": fn(*mut CodecContext, *const Packet) -> c_int,
    receive = c"avcodec_receive_frame": fn(*mut CodecContext, *mut Frame) -> c_int,
    send_frame = c"avcodec_send_frame": fn(*mut CodecContext, *const Frame) -> c_int,
    receive_packet = c"avcodec_receive_packet": fn(*mut CodecContext, *mut Packet) -> c_int,
    new_packet = c"av_packet_alloc": fn() -> *mut Packet,
    fill_packet = c"av_new_packet": fn(*mut Packet, c_int) -> c_int,
    free_packet = c"av_packet_free": fn(*mut *mut Packet),
    new_frame = c"av_frame_alloc": fn() -> *mut Frame,
    free_frame = c"av_frame_free": fn(*mut *mut Frame),
    map_frame = c"av_hwframe_map": fn(*mut Frame, *const Frame, c_int) -> c_int,
    copy_frame = c"av_hwframe_transfer_data": fn(*mut Frame, *const Frame, c_int) -> c_int,
    format = c"av_get_pix_fmt": fn(*const c_char) -> c_int,
    device_type = c"av_hwdevice_find_type_by_name": fn(*const c_char) -> c_int,
    open_device = c"av_hwdevice_ctx_create":
        fn(*mut *mut Buffer, c_int, *const c_char, *mut c_void, c_int) -> c_int,
    new_frames = c"av_hwframe_ctx_alloc": fn(*mut Buffer) -> *mut Buffer,
    init_frames = c"av_hwframe_ctx_init": fn(*mut Buffer) -> c_int,
    frame_of = c"av_hwframe_get_buffer": fn(*mut Buffer, *mut Frame, c_int) -> c_int,
    new_buffer = c"av_buffer_allocz": fn(usize) -> *mut Buffer,
    reference = c"av_buffer_ref": fn(*const Buffer) -> *mut Buffer,
    release = c"av_buffer_unref": fn(*mut *mut Buffer),
    new_graph = c"avfilter_graph_alloc": fn() -> *mut Graph,
    free_graph = c"avfilter_graph_free": fn(*mut *mut Graph),
    find_filter = c"avfilter_get_by_name": fn(*const c_char) -> *const FilterKind,
    new_filter = c"avfilter_graph_alloc_filter":
        fn(*mut Graph, *const FilterKind, *const c_char) -> *mut Filter,
    init_filter = c"avfilter_init_str": fn(*mut Filter, *const c_char) -> c_int,
    link_filters = c"avfilter_link": fn(*mut Filter, c_uint, *mut Filter, c_uint) -> c_int,
    configure_graph = c"avfilter_graph_config": fn(*mut Graph, *mut c_void) -> c_int,
    new_source_parameters = c"av_buffersrc_parameters_alloc": fn() -> *mut SourceParameters,
    set_source_parameters = c"av_buffersrc_parameters_set":
        fn(*mut Filter, *mut SourceParameters) -> c_int,
    free = c"av_free": fn(*mut c_void),
    filter_frame = c"av_buffersrc_add_frame": fn(*mut Filter, *mut Frame) -> c_int,
    filtered_frame = c"av_buffersink_get_frame": fn(*mut Filter, *mut Frame) -> c_int,
    filtered_frames = c"av_buffersink_get_hw_frames_ctx": fn(*const Filter) -> *mut Buffer,
    describe = c"av_strerror": fn(c_int, *mut c_char, usize) -> c_int,
});

functions!(pub(crate) Va {
    entrypoint_count = c"vaMaxNumEntrypoints": fn(*mut c_void) -> c_int,
    entrypoints = c"vaQueryConfigEntrypoints":
        fn(*mut c_void, c_int, *mut c_int, *mut c_int) -> c_int,
    attributes = c"vaGetConfigAttributes":
        fn(*mut c_void, c_int, c_int, *mut VaAttribute, c_int) -> c_int,
});

/// The two libraries. The first writes its log on the standard error.
pub struct Library {
    pub codecs: Codecs,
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
    pub fn check(&self, status: c_int) -> Result<()> {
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
