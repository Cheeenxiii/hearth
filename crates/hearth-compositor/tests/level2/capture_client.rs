//! A client of the capture socket that says exactly the requests a scenario
//! wants, wrong ones included. `hearth_capture` is the client that says the
//! right ones.

use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use rustix::event::{PollFd, PollFlags, poll};
use rustix::fs::{MemfdFlags, memfd_create};
use wayland_client::backend::WaylandError;
use wayland_client::backend::protocol::ProtocolError;
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer, wl_registry, wl_shm, wl_shm_pool};
use wayland_client::{
    Connection, Dispatch, DispatchError, EventQueue, QueueHandle, WEnum, delegate_noop,
};
use wayland_protocols::ext::image_capture_source::v1::client::ext_image_capture_source_v1::ExtImageCaptureSourceV1;
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_frame_v1::{self, ExtImageCopyCaptureFrameV1, FailureReason},
    ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
    ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1},
};

use crate::client::{read_events, timespec};
use crate::harness::{CAPTURE_SOCKET_NAME, TIMEOUT};
use crate::protocols::hearth_capture::hearth_capture_v1::HearthCaptureV1;

/// How a capture ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// With a picture: what is new in it as (x, y, width, height), and when it
    /// is shown.
    Ready {
        damage: Vec<(i32, i32, i32, i32)>,
        time: Duration,
    },
    Failed(FailureReason),
}

/// What the compositor said, of every session.
#[derive(Default)]
pub struct Events {
    size: (u32, u32),
    /// The sizes given, each once its constraints were whole.
    pub sizes: Vec<(u32, u32)>,
    pub stopped: usize,
    damage: Vec<(i32, i32, i32, i32)>,
    time: Duration,
    pub outcomes: Vec<Outcome>,
}

pub struct CaptureClient {
    connection: Connection,
    queue: EventQueue<Events>,
    globals: GlobalList,
    pub events: Events,
    pub captures: HearthCaptureV1,
    pub manager: ExtImageCopyCaptureManagerV1,
    shm: wl_shm::WlShm,
}

impl CaptureClient {
    pub fn connect(runtime_dir: &Path) -> anyhow::Result<CaptureClient> {
        let stream = UnixStream::connect(runtime_dir.join(CAPTURE_SOCKET_NAME))?;
        let connection = Connection::from_socket(stream)?;
        let (globals, queue) = registry_queue_init::<Events>(&connection)?;
        let handle = queue.handle();
        Ok(CaptureClient {
            captures: globals.bind(&handle, 1..=1, ())?,
            manager: globals.bind(&handle, 1..=1, ())?,
            shm: globals.bind(&handle, 1..=1, ())?,
            connection,
            queue,
            globals,
            events: Events::default(),
        })
    }

    /// The interfaces of the globals, in alphabetical order.
    pub fn interfaces(&self) -> Vec<String> {
        let mut interfaces: Vec<String> = self
            .globals
            .contents()
            .with_list(|globals| globals.iter().map(|g| g.interface.clone()).collect());
        interfaces.sort();
        interfaces
    }

    /// Has the compositor announce the globals again.
    pub fn ask_globals(&self) {
        self.connection
            .display()
            .get_registry(&self.queue.handle(), ());
    }

    pub fn source(&self, (width, height): (u32, u32)) -> ExtImageCaptureSourceV1 {
        self.captures
            .create_game_source(width, height, &self.queue.handle(), ())
    }

    pub fn session(&self, source: &ExtImageCaptureSourceV1) -> ExtImageCopyCaptureSessionV1 {
        self.session_with(source, Options::empty())
    }

    pub fn session_with(
        &self,
        source: &ExtImageCaptureSourceV1,
        options: Options,
    ) -> ExtImageCopyCaptureSessionV1 {
        self.manager
            .create_session(source, options, &self.queue.handle(), ())
    }

    /// A session of the open game at `size`, once it said what it takes.
    pub fn open(&mut self, size: (u32, u32)) -> anyhow::Result<ExtImageCopyCaptureSessionV1> {
        let told = self.events.sizes.len();
        let session = self.session(&self.source(size));
        self.wait_for("the constraints", |events| events.sizes.len() > told)?;
        Ok(session)
    }

    pub fn frame(&self, session: &ExtImageCopyCaptureSessionV1) -> ExtImageCopyCaptureFrameV1 {
        session.create_frame(&self.queue.handle(), ())
    }

    pub fn buffer(
        &self,
        (width, height): (i32, i32),
        format: wl_shm::Format,
    ) -> anyhow::Result<wl_buffer::WlBuffer> {
        let handle = self.queue.handle();
        let stride = width * 4;
        let file = File::from(memfd_create("hearth-level2", MemfdFlags::CLOEXEC)?);
        file.set_len(u64::try_from(stride * height)?)?;
        let pool = self
            .shm
            .create_pool(file.as_fd(), stride * height, &handle, ());
        let buffer = pool.create_buffer(0, width, height, stride, format, &handle, ());
        pool.destroy();
        Ok(buffer)
    }

    /// Captures `session` once to `buffer` and returns how that ended.
    pub fn capture(
        &mut self,
        session: &ExtImageCopyCaptureSessionV1,
        buffer: &wl_buffer::WlBuffer,
    ) -> anyhow::Result<Outcome> {
        let ended = self.events.outcomes.len();
        let frame = self.frame(session);
        frame.attach_buffer(buffer);
        frame.capture();
        self.wait_for("the end of a capture", |events| {
            events.outcomes.len() > ended
        })?;
        frame.destroy();
        let outcome = self.events.outcomes.last();
        outcome.cloned().context("the outcome disappeared")
    }

    /// Sends the requests made so far, and reads nothing.
    pub fn flush(&self) -> anyhow::Result<()> {
        Ok(self.connection.flush()?)
    }

    pub fn wait_for(
        &mut self,
        what: &str,
        condition: impl Fn(&Events) -> bool,
    ) -> anyhow::Result<()> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            self.queue.dispatch_pending(&mut self.events)?;
            if condition(&self.events) {
                return Ok(());
            }
            self.connection.flush()?;
            let Some(guard) = self.queue.prepare_read() else {
                continue;
            };
            let left = deadline.saturating_duration_since(Instant::now());
            let left = timespec(left)?;
            if poll(
                &mut [PollFd::new(&self.connection, PollFlags::IN)],
                Some(&left),
            )? == 0
            {
                bail!("{what} did not come within {TIMEOUT:?}");
            }
            read_events(guard)?;
        }
    }

    /// Waits for the protocol error that ends the connection.
    pub fn expect_protocol_error(&mut self) -> anyhow::Result<ProtocolError> {
        let Err(error) = self.wait_for("a protocol error", |_| false) else {
            bail!("the compositor posted no protocol error");
        };
        let error = match error.downcast::<DispatchError>() {
            Ok(DispatchError::Backend(error)) => error,
            Ok(error) => return Err(error.into()),
            Err(error) => error.downcast::<WaylandError>()?,
        };
        match error {
            WaylandError::Protocol(error) => Ok(error),
            error => Err(error.into()),
        }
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
        match event {
            Event::BufferSize { width, height } => events.size = (width, height),
            Event::Done => events.sizes.push(events.size),
            Event::Stopped => events.stopped += 1,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, ()> for Events {
    fn event(
        events: &mut Self,
        _frame: &ExtImageCopyCaptureFrameV1,
        event: ext_image_copy_capture_frame_v1::Event,
        _data: &(),
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
        use ext_image_copy_capture_frame_v1::Event;
        match event {
            Event::Damage {
                x,
                y,
                width,
                height,
            } => events.damage.push((x, y, width, height)),
            Event::PresentationTime {
                tv_sec_lo, tv_nsec, ..
            } => events.time = Duration::new(tv_sec_lo.into(), tv_nsec),
            Event::Ready => {
                let damage = std::mem::take(&mut events.damage);
                let time = events.time;
                events.outcomes.push(Outcome::Ready { damage, time });
            }
            Event::Failed {
                reason: WEnum::Value(reason),
            } => events.outcomes.push(Outcome::Failed(reason)),
            _ => {}
        }
    }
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

delegate_noop!(Events: ignore wl_registry::WlRegistry);
delegate_noop!(Events: ignore wl_shm::WlShm);
delegate_noop!(Events: wl_shm_pool::WlShmPool);
delegate_noop!(Events: ignore wl_buffer::WlBuffer);
delegate_noop!(Events: HearthCaptureV1);
delegate_noop!(Events: ExtImageCaptureSourceV1);
delegate_noop!(Events: ExtImageCopyCaptureManagerV1);
