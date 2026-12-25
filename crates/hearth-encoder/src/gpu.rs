//! Any codec on a GPU, through FFmpeg and VA-API: the GPU turns the pixels into samples and
//! encodes them, and nothing goes through the processor but the stream. Unverified: no GPU has
//! encoded with it yet.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_int};
use std::fs::File;
use std::io::{Seek as _, SeekFrom};
use std::os::fd::AsRawFd as _;
use std::ptr::{self, NonNull};
use std::sync::Arc;

use hearth_ffmpeg::library::{
    BT709, DRM_PLANES, DrmFrame, Filter, Frames, Graph, MAP_DIRECT, MAP_READ, PACKET_KEY,
    PICTURE_KEY, RANGE_FULL, Rational, SPACE_RGB,
};
use hearth_ffmpeg::{Context, Gpu, OwnedBuffer, OwnedFrame, OwnedPacket};

use crate::{Codec, Error, GpuSource, Library, Result, Settings, Source};

/// To the colours that the crate promises.
const SCALE: &CStr = c"format=nv12:out_color_matrix=bt709:out_range=limited\
:out_color_primaries=bt709:out_color_transfer=bt709:out_chroma_location=left";

/// What FFmpeg calls the pixels in memory.
const IN_MEMORY: &CStr = c"bgr0";

pub struct GpuEncoder {
    device: OwnedBuffer,
    settings: Settings,
    low_power: bool,
    pipeline: Option<Pipeline>,
    count: i64,
}

/// What encodes pictures whose pixels are in one format.
struct Pipeline {
    /// `AV_PIX_FMT_*`, of the pixels.
    pixels: c_int,
    pool: OwnedBuffer,
    converter: Converter,
    /// None until the next picture, which it starts a stream with.
    context: Option<Context>,
}

impl GpuEncoder {
    pub fn new(settings: &Settings, gpu: &Gpu) -> Result<Self> {
        let encoding = gpu.encodes(settings.codec);
        let encoding = encoding
            .filter(|_| settings.rate > 0)
            .ok_or(Error::NotOnGpu)?;
        let (width, height) = settings.size;
        if width > encoding.largest.0 || height > encoding.largest.1 {
            return Err(Error::Size(width, height));
        }
        Ok(Self {
            device: gpu.device().share()?,
            settings: *settings,
            low_power: encoding.low_power,
            pipeline: None,
            count: 0,
        })
    }

    /// A picture in memory is of the size of the settings.
    pub fn encode(&mut self, source: &Source<'_>, key: bool) -> Result<(Vec<u8>, bool)> {
        let library = Arc::clone(self.device.library());
        let name = match source {
            Source::Memory { .. } => IN_MEMORY,
            Source::Gpu(source) => pixels(source.format).ok_or(Error::Source)?,
        };
        let pixels = format(&library, name);
        let pipeline = match self.pipeline.take() {
            Some(pipeline) if pipeline.pixels == pixels => pipeline,
            _ => Pipeline::new(&self.device, &self.settings, pixels)?,
        };
        let pipeline = self.pipeline.insert(pipeline);

        let mut frame = match source {
            Source::Memory { pixels, pitch } => pipeline.upload(pixels, *pitch)?,
            Source::Gpu(source) => pipeline.import(source)?,
        };
        let fields = frame.fields_mut();
        fields.space = SPACE_RGB;
        fields.range = RANGE_FULL;
        // The screen's own curve is kept: the same is said of both sides.
        fields.primaries = BT709;
        fields.transfer = BT709;
        let mut frame = pipeline.converter.convert(frame)?;
        frame.fields_mut().presentation_time = self.count;
        frame.fields_mut().kind = if key { PICTURE_KEY } else { 0 };
        self.count += 1;

        let context = match pipeline.context.take() {
            Some(context) => context,
            None => open(&self.settings, self.low_power, &pipeline.converter)?,
        };
        let context = pipeline.context.insert(context);
        let packet = OwnedPacket::new(&library)?;
        // SAFETY: the context is open, the frame valid and the packet empty.
        unsafe {
            library.check((library.codecs.send_frame)(
                context.as_ptr(),
                frame.as_ptr(),
            ))?;
            library.check((library.codecs.receive_packet)(
                context.as_ptr(),
                packet.as_ptr(),
            ))?;
        }
        Ok((
            packet.data().to_vec(),
            packet.fields().flags & PACKET_KEY != 0,
        ))
    }

    /// No encoder of FFmpeg's through VA-API changes its rate while it is open.
    pub fn set_bit_rate(&mut self, bit_rate: u32) {
        self.settings.bit_rate = bit_rate;
        if let Some(pipeline) = &mut self.pipeline {
            pipeline.context = None;
        }
    }
}

impl Pipeline {
    fn new(device: &OwnedBuffer, settings: &Settings, pixels: c_int) -> Result<Self> {
        let library = device.library();
        // SAFETY: the device is valid, and the new reference is given to the value.
        let pool = unsafe {
            OwnedBuffer::from_raw(library, (library.codecs.new_frames)(device.as_ptr()))
        }?;
        // SAFETY: a pool of frames holds their description, which nothing else has yet.
        let frames = unsafe { &mut *pool.data().cast::<Frames>() };
        frames.format = format(library, c"vaapi");
        frames.samples = pixels;
        (frames.width, frames.height) = (settings.size.0 as c_int, settings.size.1 as c_int);
        // SAFETY: the description is complete.
        library.check(unsafe { (library.codecs.init_frames)(pool.as_ptr()) })?;
        Ok(Self {
            pixels,
            converter: Converter::new(&pool, settings.rate)?,
            pool,
            context: None,
        })
    }

    /// Copies a picture to the GPU.
    fn upload(&self, pixels: &[u8], pitch: usize) -> Result<OwnedFrame> {
        let library = self.pool.library();
        let mut source = self.frame(self.pixels)?;
        let fields = source.fields_mut();
        // The library only reads it, before this function returns.
        fields.data[0] = pixels.as_ptr().cast_mut();
        fields.line_size[0] = c_int::try_from(pitch).map_err(|_| Error::Source)?;
        let frame = OwnedFrame::new(library)?;
        // SAFETY: the pool is ready and `frame` empty; `source` has a whole picture, of the
        // size of the pool.
        unsafe {
            library.check((library.codecs.frame_of)(
                self.pool.as_ptr(),
                frame.as_ptr(),
                0,
            ))?;
            library.check((library.codecs.copy_frame)(
                frame.as_ptr(),
                source.as_ptr(),
                0,
            ))?;
        }
        Ok(frame)
    }

    /// Makes a frame of memory that the GPU already has.
    fn import(&self, source: &GpuSource<'_>) -> Result<OwnedFrame> {
        if !(1..=DRM_PLANES).contains(&source.planes.len()) {
            return Err(Error::Source);
        }
        let library = self.pool.library();
        let mut described = self.frame(format(library, c"drm_prime"))?;
        // SAFETY: the new reference is given to the frame, which has none.
        let buffer = unsafe { (library.codecs.new_buffer)(size_of::<DrmFrame>()) };
        described.fields_mut().buffers[0] = buffer;
        let buffer = NonNull::new(buffer).ok_or(hearth_ffmpeg::Error::Memory)?;
        // SAFETY: the buffer has the size of the description, zeroed, which is a valid one, and
        // the alignment of any type.
        let picture = unsafe {
            let data = buffer.as_ref().data;
            described.fields_mut().data[0] = data.cast();
            &mut *data.cast::<DrmFrame>()
        };
        picture.object_count = 1;
        picture.objects[0].fd = source.buffer.as_raw_fd();
        picture.objects[0].size = size(source)?;
        picture.objects[0].modifier = source.modifier;
        picture.layer_count = 1;
        let layer = &mut picture.layers[0];
        layer.format = source.format;
        layer.plane_count = source.planes.len() as c_int;
        for (plane, from) in layer.planes.iter_mut().zip(source.planes) {
            plane.offset = from.offset as isize;
            plane.pitch = from.pitch as isize;
        }

        let mut frame = OwnedFrame::new(library)?;
        frame.fields_mut().format = format(library, c"vaapi");
        // SAFETY: the pool is valid, and the new reference is given to the frame. `described`
        // is complete, and `frame` is empty but for the format and the pool.
        library.check(unsafe {
            frame.fields_mut().frames = (library.codecs.reference)(self.pool.as_ptr());
            (library.codecs.map_frame)(frame.as_ptr(), described.as_ptr(), MAP_READ | MAP_DIRECT)
        })?;
        Ok(frame)
    }

    /// An empty frame of the size of the pictures.
    fn frame(&self, format: c_int) -> Result<OwnedFrame> {
        // SAFETY: the description does not change once the pool is ready.
        let pool = unsafe { &*self.pool.data().cast::<Frames>() };
        let mut frame = OwnedFrame::new(self.pool.library())?;
        let fields = frame.fields_mut();
        fields.format = format;
        (fields.width, fields.height) = (pool.width, pool.height);
        Ok(frame)
    }
}

/// Opens an encoder of what `converter` gives.
fn open(settings: &Settings, low_power: bool, converter: &Converter) -> Result<Context> {
    let library = converter.library();
    let mut context = Context::encoder(library, settings.codec.encoder())?;
    let bit_rate = CString::new(settings.bit_rate.to_string()).unwrap_or_default();
    let options = [
        // The same rate for each picture, where the GPU can.
        (c"b", bit_rate.as_c_str()),
        (c"maxrate", &bit_rate),
        // Key pictures come when they are asked for, and each picture before the next.
        (c"g", c"2147483647"),
        (c"bf", c"0"),
        (c"async_depth", c"1"),
        (c"low_power", if low_power { c"1" } else { c"0" }),
        (c"color_primaries", c"bt709"),
        (c"color_trc", c"bt709"),
        (c"colorspace", c"bt709"),
        (c"color_range", c"tv"),
        (c"chroma_sample_location", c"left"),
    ];
    for (name, value) in options {
        context.set(name, value)?;
    }
    if settings.codec == Codec::H264 {
        context.set(c"profile", c"constrained_baseline")?;
    }
    let pool = converter.pool()?;
    // SAFETY: both are valid, and the context takes a reference of its own.
    library.check(unsafe {
        (library.codecs.set_input)(context.as_ptr(), pool.as_ptr(), settings.rate as c_int)
    })?;
    context.open()?;
    Ok(context)
}

/// The filters that turn pixels into samples.
struct Converter {
    library: Arc<Library>,
    graph: NonNull<Graph>,
    source: *mut Filter,
    sink: *mut Filter,
}

// SAFETY: the graph belongs to this value alone, and the library has no thread in mind.
unsafe impl Send for Converter {}

impl Converter {
    /// For frames of `pool`.
    fn new(pool: &OwnedBuffer, rate: u32) -> Result<Self> {
        let library = pool.library();
        let codecs = &library.codecs;
        // SAFETY: it has no conditions.
        let graph = unsafe { (codecs.new_graph)() };
        // From here on, dropping it frees the graph, with its filters.
        let mut this = Self {
            library: Arc::clone(library),
            graph: NonNull::new(graph).ok_or(hearth_ffmpeg::Error::Memory)?,
            source: ptr::null_mut(),
            sink: ptr::null_mut(),
        };
        // The GPU does the work.
        // SAFETY: a graph starts with its class, as the options need, and both texts are C
        // strings.
        library.check(unsafe {
            (codecs.set_option)(graph.cast(), c"threads".as_ptr(), c"1".as_ptr(), 0)
        })?;
        this.source = this.filter(c"buffer")?;
        let scale = this.filter(c"scale_vaapi")?;
        this.sink = this.filter(c"buffersink")?;
        this.describe_source(pool, rate)?;
        // SAFETY: the filters are of this graph and not started, and the text a C string.
        unsafe {
            library.check((codecs.init_filter)(this.source, ptr::null()))?;
            library.check((codecs.init_filter)(scale, SCALE.as_ptr()))?;
            library.check((codecs.init_filter)(this.sink, ptr::null()))?;
            library.check((codecs.link_filters)(this.source, 0, scale, 0))?;
            library.check((codecs.link_filters)(scale, 0, this.sink, 0))?;
            library.check((codecs.configure_graph)(graph, ptr::null_mut()))?;
        }
        Ok(this)
    }

    /// Adds a filter to the graph, which frees it.
    fn filter(&self, name: &CStr) -> Result<*mut Filter> {
        let codecs = &self.library.codecs;
        // SAFETY: the name is a C string, and the library accepts null for a filter that it
        // does not have.
        let filter = unsafe {
            let kind = (codecs.find_filter)(name.as_ptr());
            (codecs.new_filter)(self.graph.as_ptr(), kind, name.as_ptr())
        };
        if filter.is_null() {
            return Err(hearth_ffmpeg::Error::Memory.into());
        }
        Ok(filter)
    }

    fn describe_source(&self, pool: &OwnedBuffer, rate: u32) -> Result<()> {
        let codecs = &self.library.codecs;
        // SAFETY: a pool holds the description of its frames.
        let frames = unsafe { &*pool.data().cast::<Frames>() };
        // SAFETY: it has no conditions.
        let parameters = unsafe { (codecs.new_source_parameters)() };
        let mut parameters = NonNull::new(parameters).ok_or(hearth_ffmpeg::Error::Memory)?;
        // SAFETY: the parameters are this function's until they are freed. The filter copies
        // them, and takes a reference of its own to the pool.
        let status = unsafe {
            let fields = parameters.as_mut();
            fields.format = frames.format;
            fields.time_base = Rational {
                numerator: 1,
                denominator: rate as c_int,
            };
            (fields.width, fields.height) = (frames.width, frames.height);
            fields.frames = pool.as_ptr();
            (fields.space, fields.range) = (SPACE_RGB, RANGE_FULL);
            let status = (codecs.set_source_parameters)(self.source, parameters.as_ptr());
            (codecs.free)(parameters.as_ptr().cast());
            status
        };
        Ok(self.library.check(status)?)
    }

    fn library(&self) -> &Arc<Library> {
        &self.library
    }

    /// The pool of the frames that come out.
    fn pool(&self) -> Result<OwnedBuffer> {
        // SAFETY: the graph is configured, and the new reference is given to the value.
        let pool = unsafe {
            let pool = (self.library.codecs.filtered_frames)(self.sink);
            OwnedBuffer::from_raw(&self.library, (self.library.codecs.reference)(pool))
        }?;
        Ok(pool)
    }

    fn convert(&mut self, frame: OwnedFrame) -> Result<OwnedFrame> {
        let codecs = &self.library.codecs;
        let converted = OwnedFrame::new(&self.library)?;
        // SAFETY: the graph is configured for this frame, whose references it takes, and
        // `converted` is empty.
        unsafe {
            self.library
                .check((codecs.filter_frame)(self.source, frame.as_ptr()))?;
            self.library
                .check((codecs.filtered_frame)(self.sink, converted.as_ptr()))?;
        }
        Ok(converted)
    }
}

impl Drop for Converter {
    fn drop(&mut self) {
        let mut graph = self.graph.as_ptr();
        // SAFETY: the graph is this value's, and is freed once.
        unsafe { (self.library.codecs.free_graph)(&raw mut graph) };
    }
}

/// `AV_PIX_FMT_*`, by its name.
fn format(library: &Library, name: &CStr) -> c_int {
    // SAFETY: the name is a C string.
    unsafe { (library.codecs.format)(name.as_ptr()) }
}

/// What FFmpeg calls the pixels of a `DRM_FORMAT_*`.
fn pixels(format: u32) -> Option<&'static CStr> {
    match &format.to_le_bytes() {
        b"XR24" => Some(c"bgr0"),
        b"AR24" => Some(c"bgra"),
        b"XB24" => Some(c"rgb0"),
        b"AB24" => Some(c"rgba"),
        _ => None,
    }
}

/// The bytes of a dmabuf, which some drivers ask for: its end is there.
fn size(source: &GpuSource<'_>) -> Result<usize> {
    let end = source
        .buffer
        .try_clone_to_owned()
        .and_then(|buffer| File::from(buffer).seek(SeekFrom::End(0)))
        .map_err(|_| Error::Source)?;
    usize::try_from(end).map_err(|_| Error::Source)
}
