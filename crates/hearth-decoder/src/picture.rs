//! A decoded picture.

use std::os::fd::BorrowedFd;
use std::ptr::NonNull;
use std::sync::Arc;

use crate::library::{DrmFrame, DrmPlane, Frame, MAP_READ};
use crate::{Error, Library, Result};

/// A frame of the library's, with what it refers to.
pub(crate) struct OwnedFrame {
    library: Arc<Library>,
    frame: NonNull<Frame>,
}

// SAFETY: the frame belongs to this value alone, and what it refers to is counted atomically.
unsafe impl Send for OwnedFrame {}

impl OwnedFrame {
    pub(crate) fn new(library: &Arc<Library>) -> Result<Self> {
        // SAFETY: it has no conditions.
        let frame = unsafe { (library.codecs.new_frame)() };
        Ok(Self {
            library: Arc::clone(library),
            frame: NonNull::new(frame).ok_or(Error::Memory)?,
        })
    }

    pub(crate) fn as_ptr(&self) -> *mut Frame {
        self.frame.as_ptr()
    }

    fn fields(&self) -> &Frame {
        // SAFETY: the frame is valid as long as this value, which nothing else writes to.
        unsafe { self.frame.as_ref() }
    }
}

impl Drop for OwnedFrame {
    fn drop(&mut self) {
        let mut frame = self.frame.as_ptr();
        // SAFETY: the frame is this value's, and is freed once.
        unsafe { (self.library.codecs.free_frame)(&raw mut frame) };
    }
}

/// A decoded picture. The decoder does not write in it again until it is dropped.
pub struct Picture {
    frame: OwnedFrame,
    on_gpu: bool,
}

/// Where the samples of a picture are.
pub enum Planes<'a> {
    /// Y, then U and V at half the width and height.
    Memory([MemoryPlane<'a>; 3]),
    /// Y, then U and V, together or apart, as the GPU lays them out.
    Gpu(Vec<GpuLayer<'a>>),
}

pub struct MemoryPlane<'a> {
    /// Up to the last sample of the last line.
    pub samples: &'a [u8],
    /// From the start of a line to that of the next one.
    pub pitch: usize,
}

/// Samples in the memory of the GPU.
pub struct GpuLayer<'a> {
    /// `DRM_FORMAT_*`.
    pub format: u32,
    /// Up to four: the samples, and what the GPU needs to read them when it compressed them.
    pub planes: Vec<GpuPlane<'a>>,
}

pub struct GpuPlane<'a> {
    pub buffer: BorrowedFd<'a>,
    pub modifier: u64,
    pub offset: u32,
    pub pitch: u32,
}

impl Picture {
    /// Takes what the decoder gave. It turns to the processor by itself when the GPU refuses a
    /// stream, which is an error for one that was to be decoded `on_gpu`.
    pub(crate) fn new(frame: OwnedFrame, on_gpu: bool) -> Result<Self> {
        let codecs = &frame.library.codecs;
        // SAFETY: the names are C strings.
        let [in_memory, vaapi, drm] = unsafe {
            [c"yuv420p", c"vaapi", c"drm_prime"].map(|name| (codecs.format)(name.as_ptr()))
        };
        let format = frame.fields().format;
        if !on_gpu {
            return if format == in_memory {
                Ok(Self { frame, on_gpu })
            } else {
                Err(Error::Format(format))
            };
        }
        if format != vaapi {
            return Err(Error::NotOnGpu);
        }
        let mapped = OwnedFrame::new(&frame.library)?;
        // SAFETY: `mapped` is empty but for the format asked for, and once mapped it holds a
        // reference to the decoder's frame. Reading waits until the picture is decoded.
        frame.library.check(unsafe {
            (*mapped.as_ptr()).format = drm;
            (codecs.map_frame)(mapped.as_ptr(), frame.as_ptr(), MAP_READ)
        })?;
        Ok(Self {
            frame: mapped,
            on_gpu,
        })
    }

    pub fn size(&self) -> (u32, u32) {
        let fields = self.frame.fields();
        (fields.width.unsigned_abs(), fields.height.unsigned_abs())
    }

    pub fn planes(&self) -> Result<Planes<'_>> {
        if self.on_gpu {
            let layers = self.gpu_layers().ok_or(Error::Layers)?;
            Ok(Planes::Gpu(layers))
        } else {
            let planes = [0, 1, 2].map(|plane| self.memory_plane(plane));
            Ok(Planes::Memory(planes))
        }
    }

    fn memory_plane(&self, plane: usize) -> MemoryPlane<'_> {
        let fields = self.frame.fields();
        let pitch = fields.line_size[plane].unsigned_abs() as usize;
        let [width, lines] = [fields.width, fields.height].map(|length| {
            let length = length.unsigned_abs() as usize;
            if plane == 0 {
                length
            } else {
                length.div_ceil(2)
            }
        });
        let length = pitch * lines.saturating_sub(1) + width;
        // SAFETY: each plane of a picture in memory has that many lines of that pitch, which
        // is positive for a decoder's own pictures, for as long as the frame. What follows the
        // last sample may not be the frame's, when the stream crops its pictures.
        let samples = unsafe { std::slice::from_raw_parts(fields.data[plane], length) };
        MemoryPlane { samples, pitch }
    }

    /// Nothing if the description does not hold together.
    fn gpu_layers(&self) -> Option<Vec<GpuLayer<'_>>> {
        // SAFETY: a frame mapped to `drm_prime` has its description there.
        let picture = unsafe { &*self.frame.fields().data[0].cast::<DrmFrame>() };
        let objects = first(&picture.objects, picture.object_count)?;
        let layers = first(&picture.layers, picture.layer_count)?;
        let plane = |plane: &DrmPlane| {
            let object = objects.get(usize::try_from(plane.object).ok()?)?;
            Some(GpuPlane {
                // SAFETY: the descriptor is open for as long as the frame.
                buffer: unsafe { BorrowedFd::borrow_raw(object.fd) },
                modifier: object.modifier,
                offset: plane.offset.try_into().ok()?,
                pitch: plane.pitch.try_into().ok()?,
            })
        };
        layers
            .iter()
            .map(|layer| {
                let planes = first(&layer.planes, layer.plane_count)?;
                Some(GpuLayer {
                    format: layer.format,
                    planes: planes.iter().map(plane).collect::<Option<_>>()?,
                })
            })
            .collect()
    }
}

fn first<T>(all: &[T], count: i32) -> Option<&[T]> {
    all.get(..usize::try_from(count).ok()?)
}
