//! A decoded picture.

use std::os::fd::BorrowedFd;
use std::ptr::NonNull;
use std::sync::Arc;

use crate::library::{DrmFrame, Frame, MAP_READ};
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
    Gpu(Vec<GpuPlane<'a>>),
}

pub struct MemoryPlane<'a> {
    pub samples: &'a [u8],
    /// From the start of a line to that of the next one.
    pub pitch: usize,
}

pub struct GpuPlane<'a> {
    pub buffer: BorrowedFd<'a>,
    /// `DRM_FORMAT_*`.
    pub format: u32,
    pub modifier: u64,
    pub offset: u32,
    pub pitch: u32,
}

impl Picture {
    pub(crate) fn new(frame: OwnedFrame) -> Result<Self> {
        let codecs = &frame.library.codecs;
        // SAFETY: the names are C strings.
        let [in_memory, vaapi, drm] = unsafe {
            [c"yuv420p", c"vaapi", c"drm_prime"].map(|name| (codecs.format)(name.as_ptr()))
        };
        let format = frame.fields().format;
        if format == in_memory {
            return Ok(Self {
                frame,
                on_gpu: false,
            });
        }
        if format != vaapi {
            return Err(Error::Format(format));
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
            on_gpu: true,
        })
    }

    pub fn size(&self) -> (u32, u32) {
        let fields = self.frame.fields();
        (fields.width.unsigned_abs(), fields.height.unsigned_abs())
    }

    pub fn planes(&self) -> Planes<'_> {
        if self.on_gpu {
            Planes::Gpu(self.gpu_planes())
        } else {
            Planes::Memory([0, 1, 2].map(|plane| self.memory_plane(plane)))
        }
    }

    fn memory_plane(&self, plane: usize) -> MemoryPlane<'_> {
        let fields = self.frame.fields();
        let pitch = fields.line_size[plane].unsigned_abs() as usize;
        let height = fields.height.unsigned_abs() as usize;
        let lines = if plane == 0 {
            height
        } else {
            height.div_ceil(2)
        };
        // SAFETY: each plane of a picture in memory has that many lines of that pitch, which
        // is positive for a decoder's own pictures, for as long as the frame.
        let samples = unsafe { std::slice::from_raw_parts(fields.data[plane], pitch * lines) };
        MemoryPlane { samples, pitch }
    }

    fn gpu_planes(&self) -> Vec<GpuPlane<'_>> {
        // SAFETY: a frame mapped to `drm_prime` has its description there.
        let picture = unsafe { &*self.frame.fields().data[0].cast::<DrmFrame>() };
        let count = |count: i32| usize::try_from(count).unwrap_or(0);
        let layers = picture.layers.iter().take(count(picture.layer_count));
        layers
            .flat_map(|layer| {
                let planes = layer.planes.iter().take(count(layer.plane_count));
                planes.filter_map(|plane| {
                    let object = &picture.objects[..count(picture.object_count)]
                        .get(usize::try_from(plane.object).ok()?)?;
                    Some(GpuPlane {
                        // SAFETY: the descriptor is open for as long as the frame.
                        buffer: unsafe { BorrowedFd::borrow_raw(object.fd) },
                        format: layer.format,
                        modifier: object.modifier,
                        offset: plane.offset.try_into().ok()?,
                        pitch: plane.pitch.try_into().ok()?,
                    })
                })
            })
            .collect()
    }
}
