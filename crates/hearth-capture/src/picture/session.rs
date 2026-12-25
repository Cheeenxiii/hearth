//! A connection to the compositor with one session of `ext-image-copy-capture-v1`.

use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer, wl_registry, wl_shm, wl_shm_pool};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::image_capture_source::v1::client::ext_image_capture_source_v1::ExtImageCaptureSourceV1;
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_frame_v1::{self, ExtImageCopyCaptureFrameV1, FailureReason},
    ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
    ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1},
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_buffer_params_v1::{self, ZwpLinuxBufferParamsV1},
    zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
};

use super::gpu::{Dmabuf, Gpu};
use super::memory::SharedMemory;
use super::protocols::hearth_capture_v1::HearthCaptureV1;
use super::{Content, Error, Memory, Result, Size};

const BYTES_PER_PIXEL: u32 = 4;

/// A buffer that the compositor draws pictures to.
pub struct Buffer {
    pub size: Size,
    pixels: Pixels,
    object: wl_buffer::WlBuffer,
}

enum Pixels {
    Gpu(Dmabuf),
    Shared(SharedMemory),
}

impl Buffer {
    pub fn content(&self) -> Content<'_> {
        match &self.pixels {
            Pixels::Gpu(dmabuf) => Content::Gpu(dmabuf),
            Pixels::Shared(memory) => Content::Memory {
                bytes: memory.bytes(),
                stride: (self.size.width * BYTES_PER_PIXEL) as usize,
            },
        }
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.object.destroy();
    }
}

/// What became of a capture.
#[derive(Debug, Clone, Copy)]
pub enum Answer {
    /// The picture is in the buffer. It is shown at this time.
    Ready(Duration),
    /// The buffer is not one that the session takes.
    OtherBuffers,
    Failed,
    Stopped,
}

pub struct Session {
    connection: Connection,
    queue: EventQueue<Events>,
    events: Events,
    shm: wl_shm::WlShm,
    dmabuf: Option<ZwpLinuxDmabufV1>,
    session: ExtImageCopyCaptureSessionV1,
    gpu: Option<Gpu>,
}

/// What the compositor has said.
#[derive(Default)]
struct Events {
    /// The buffers that the session takes.
    constraints: Constraints,
    constrained: bool,
    /// Those it is telling, until it has said them all.
    coming: Constraints,
    stopped: bool,
    /// When the picture of the capture under way is shown.
    time: Duration,
    answer: Option<Answer>,
    /// What became of the last buffer made from memory of the GPU.
    imported: Option<Option<wl_buffer::WlBuffer>>,
}

#[derive(Default, Clone, PartialEq)]
struct Constraints {
    size: Size,
    device: Option<u64>,
    /// DRM formats, each with its modifiers.
    formats: Vec<(u32, Vec<u64>)>,
}

impl Session {
    /// Opens the session for the open game and learns what buffers it takes.
    pub fn open(stream: UnixStream, size: Option<Size>, memory: Memory) -> Result<Session> {
        let connection = Connection::from_socket(stream)?;
        let (globals, queue) = registry_queue_init::<Events>(&connection)?;
        let handle = queue.handle();
        let shm = globals.bind(&handle, 1..=1, ())?;
        // Only a compositor that draws with a GPU has it.
        let dmabuf = match memory {
            Memory::Gpu => globals.bind(&handle, 3..=3, ()).ok(),
            Memory::Shared => None,
        };
        let sources: HearthCaptureV1 = globals.bind(&handle, 1..=1, ())?;
        let manager: ExtImageCopyCaptureManagerV1 = globals.bind(&handle, 1..=1, ())?;
        let (width, height) = size.map_or((0, 0), |size| (size.width, size.height));
        let source = sources.create_game_source(width, height, &handle, ());
        let session = manager.create_session(&source, Options::empty(), &handle, ());
        source.destroy();
        sources.destroy();
        manager.destroy();

        let mut this = Session {
            connection,
            queue,
            events: Events::default(),
            shm,
            dmabuf,
            session,
            gpu: None,
        };
        while !this.events.constrained {
            if this.events.stopped {
                return Err(Error::GameGone);
            }
            this.queue.blocking_dispatch(&mut this.events)?;
        }
        if this.dmabuf.is_some() {
            this.gpu = this
                .events
                .constraints
                .device
                .and_then(|device| Gpu::open(device).ok());
        }
        Ok(this)
    }

    pub fn size(&self) -> Size {
        self.events.constraints.size
    }

    pub fn render_node(&self) -> Option<&Path> {
        self.gpu.as_ref().map(Gpu::node)
    }

    pub fn is_stopped(&self) -> bool {
        self.events.stopped
    }

    /// Whether `buffer` is one that the session takes now.
    pub fn accepts(&self, buffer: &Buffer) -> bool {
        let format_fits = match &buffer.pixels {
            Pixels::Gpu(dmabuf) => {
                self.gpu.is_some()
                    && self
                        .events
                        .constraints
                        .formats
                        .iter()
                        .any(|(format, modifiers)| {
                            *format == dmabuf.format && modifiers.contains(&dmabuf.modifier)
                        })
            }
            Pixels::Shared(_) => self.gpu.is_none(),
        };
        format_fits && buffer.size == self.size()
    }

    /// Goes on with shared memory; false if it was used already.
    pub fn give_up_gpu(&mut self) -> bool {
        self.gpu.take().is_some()
    }

    /// A buffer that the session takes, in the memory of the GPU while that works.
    pub fn allocate(&mut self) -> Result<Buffer> {
        if let Some(buffer) = self.allocate_on_gpu()? {
            return Ok(buffer);
        }
        self.give_up_gpu();
        let size = self.size();
        let stride = size.width * BYTES_PER_PIXEL;
        let length = stride * size.height;
        let memory = SharedMemory::new(length as usize)?;
        let handle = self.queue.handle();
        // Both fit: a side has 8192 pixels at most.
        let pool = self
            .shm
            .create_pool(memory.as_fd(), length as i32, &handle, ());
        let object = pool.create_buffer(
            0,
            size.width as i32,
            size.height as i32,
            stride as i32,
            wl_shm::Format::Xrgb8888,
            &handle,
            (),
        );
        pool.destroy();
        Ok(Buffer {
            size,
            pixels: Pixels::Shared(memory),
            object,
        })
    }

    /// A buffer in the memory of the GPU, if this machine gives one that the compositor can
    /// use.
    fn allocate_on_gpu(&mut self) -> Result<Option<Buffer>> {
        let size = self.size();
        let (Some(gpu), Some(global)) = (&self.gpu, &self.dmabuf) else {
            return Ok(None);
        };
        let Ok(dmabuf) = gpu.allocate(size, &self.events.constraints.formats) else {
            return Ok(None);
        };
        let params = global.create_params(&self.queue.handle(), ());
        for (index, plane) in (0..).zip(&dmabuf.planes) {
            params.add(
                plane.fd.as_fd(),
                index,
                plane.offset,
                plane.stride,
                (dmabuf.modifier >> 32) as u32,
                dmabuf.modifier as u32,
            );
        }
        params.create(
            size.width as i32,
            size.height as i32,
            dmabuf.format,
            zwp_linux_buffer_params_v1::Flags::empty(),
        );
        self.events.imported = None;
        let imported = loop {
            if let Some(imported) = self.events.imported.take() {
                break imported;
            }
            self.queue.blocking_dispatch(&mut self.events)?;
        };
        params.destroy();
        Ok(imported.map(|object| Buffer {
            size,
            pixels: Pixels::Gpu(dmabuf),
            object,
        }))
    }

    /// Has the next picture drawn to `buffer`, all of it.
    pub fn capture(&mut self, buffer: &Buffer) {
        self.events.answer = None;
        let frame = self.session.create_frame(&self.queue.handle(), ());
        frame.attach_buffer(&buffer.object);
        frame.damage_buffer(0, 0, buffer.size.width as i32, buffer.size.height as i32);
        frame.capture();
    }

    pub fn take_answer(&mut self) -> Option<Answer> {
        self.events.answer.take()
    }

    /// Sends the requests. Those that do not fit in the socket go with the next ones.
    pub fn flush(&self) -> Result<()> {
        match self.connection.flush() {
            Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => Ok(()),
            sent => Ok(sent?),
        }
    }

    /// Takes in the events that have come, without waiting for any.
    pub fn read(&mut self) -> Result<()> {
        self.flush()?;
        if let Some(guard) = self.queue.prepare_read() {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error.into()),
            }
        }
        self.queue.dispatch_pending(&mut self.events)?;
        self.flush()
    }
}

impl AsFd for Session {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.connection.as_fd()
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for Events {
    fn event(
        events: &mut Self,
        _session: &ExtImageCopyCaptureSessionV1,
        event: ext_image_copy_capture_session_v1::Event,
        _data: &(),
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
        use ext_image_copy_capture_session_v1::Event;
        let coming = &mut events.coming;
        match event {
            Event::BufferSize { width, height } => coming.size = Size { width, height },
            Event::DmabufDevice { device } => {
                coming.device = device.try_into().ok().map(u64::from_ne_bytes);
            }
            Event::DmabufFormat { format, modifiers } => {
                let (modifiers, _) = modifiers.as_chunks();
                let modifiers = modifiers.iter().map(|bytes| u64::from_ne_bytes(*bytes));
                coming.formats.push((format, modifiers.collect()));
            }
            Event::Done => {
                events.constraints = std::mem::take(coming);
                events.constrained = true;
            }
            Event::Stopped => events.stopped = true,
            // XRGB8888, which is always there.
            Event::ShmFormat { .. } => {}
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, ()> for Events {
    fn event(
        events: &mut Self,
        frame: &ExtImageCopyCaptureFrameV1,
        event: ext_image_copy_capture_frame_v1::Event,
        _data: &(),
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
        use ext_image_copy_capture_frame_v1::Event;
        let answer = match event {
            Event::PresentationTime {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
            } => {
                let seconds = u64::from(tv_sec_hi) << 32 | u64::from(tv_sec_lo);
                events.time = Duration::from_secs(seconds) + Duration::from_nanos(tv_nsec.into());
                return;
            }
            Event::Ready => Answer::Ready(events.time),
            Event::Failed { reason } => match reason {
                WEnum::Value(FailureReason::BufferConstraints) => Answer::OtherBuffers,
                WEnum::Value(FailureReason::Stopped) => Answer::Stopped,
                _ => Answer::Failed,
            },
            // The pictures are upright.
            Event::Transform { .. } | Event::Damage { .. } => return,
            _ => return,
        };
        events.answer = Some(answer);
        frame.destroy();
    }
}

impl Dispatch<ZwpLinuxBufferParamsV1, ()> for Events {
    fn event(
        events: &mut Self,
        _params: &ZwpLinuxBufferParamsV1,
        event: zwp_linux_buffer_params_v1::Event,
        _data: &(),
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
        events.imported = match event {
            zwp_linux_buffer_params_v1::Event::Created { buffer } => Some(Some(buffer)),
            zwp_linux_buffer_params_v1::Event::Failed => Some(None),
            _ => return,
        };
    }

    wayland_client::event_created_child!(Events, ZwpLinuxBufferParamsV1, [
        zwp_linux_buffer_params_v1::EVT_CREATED_OPCODE => (wl_buffer::WlBuffer, ()),
    ]);
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Events {
    fn event(
        _events: &mut Self,
        _registry: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Events: ignore wl_shm::WlShm);
delegate_noop!(Events: wl_shm_pool::WlShmPool);
delegate_noop!(Events: ignore wl_buffer::WlBuffer);
delegate_noop!(Events: ignore ZwpLinuxDmabufV1);
delegate_noop!(Events: HearthCaptureV1);
delegate_noop!(Events: ExtImageCaptureSourceV1);
delegate_noop!(Events: ExtImageCopyCaptureManagerV1);
