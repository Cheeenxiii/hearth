//! The pictures of the open game, as `hearth-compositor` gives them: the game alone, without
//! anything the console draws over it (`protocols/wayland/hearth-capture-v1.xml`).
//!
//! ```no_run
//! use std::time::Duration;
//!
//! use hearth_capture::picture::{Content, Memory, Pictures, Size, socket, still};
//!
//! # fn main() -> hearth_capture::picture::Result<()> {
//! // One picture, whole and without loss.
//! let screenshot = still(&socket()?, None, Duration::from_secs(2))?;
//!
//! // Pictures to encode, for as long as the game is open.
//! let size = Size { width: 1280, height: 720 };
//! let mut pictures = Pictures::open(&socket()?, Some(size), Memory::Gpu)?;
//! while let Some(picture) = pictures.wait(None)? {
//!     match picture.content() {
//!         Content::Gpu(dmabuf) => println!("{:?}: {dmabuf:?}", picture.time()),
//!         Content::Memory { bytes, .. } => println!("{:?}: {}", picture.time(), bytes.len()),
//!     }
//! }
//! # Ok(())
//! # }
//! ```

mod gpu;
mod memory;
mod protocols;
mod session;

use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use wayland_client::globals::{BindError, GlobalError};
use wayland_client::{ConnectError, DispatchError, backend::WaylandError};

pub use gpu::{Dmabuf, Plane};

use session::{Answer, Buffer, Session};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The game that the pictures were of was closed, or none was open.
    #[error("the game is not open any more")]
    GameGone,
    #[error("a picture has no side of 0 pixels, nor above {MAX_SIDE}")]
    Size,
    /// The caller holds as many pictures as there may be.
    #[error("every buffer holds a picture still in use")]
    BuffersInUse,
    /// Another picture may succeed.
    #[error("the compositor could not draw a picture")]
    Failed,
    #[error("the compositor refuses the buffers it asked for")]
    Refused,
    #[error("XDG_RUNTIME_DIR is not set")]
    NoRuntimeDirectory,
    #[error("cannot reach the compositor: {0}")]
    Connection(#[from] io::Error),
    #[error("the compositor ended the connection: {0}")]
    Wayland(#[from] WaylandError),
    #[error("the compositor does not give pictures: {0}")]
    Unavailable(#[from] BindError),
}

impl From<DispatchError> for Error {
    fn from(error: DispatchError) -> Error {
        match error {
            DispatchError::Backend(error) => Error::Wayland(error),
            DispatchError::BadMessage { .. } => {
                Error::Connection(io::Error::new(io::ErrorKind::InvalidData, error))
            }
        }
    }
}

impl From<GlobalError> for Error {
    fn from(error: GlobalError) -> Error {
        match error {
            GlobalError::Backend(error) => Error::Wayland(error),
            GlobalError::InvalidId(error) => Error::Connection(io::Error::other(error)),
        }
    }
}

impl From<ConnectError> for Error {
    fn from(error: ConnectError) -> Error {
        Error::Connection(io::Error::other(error))
    }
}

/// The highest side of a picture that the compositor draws.
pub const MAX_SIDE: u32 = 8192;

/// How many pictures the caller may hold, with the one that is being drawn.
const MAX_BUFFERS: usize = 8;

/// The socket on which the compositor gives pictures in this session.
pub fn socket() -> Result<PathBuf> {
    let directory = std::env::var_os("XDG_RUNTIME_DIR").ok_or(Error::NoRuntimeDirectory)?;
    Ok(Path::new(&directory).join("wayland-hearth-capture"))
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

/// Where the pictures are to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Memory {
    /// In that of the GPU, or shared where the compositor or this machine has none to give.
    Gpu,
    /// Shared, to be read by this program. The compositor copies them out of the GPU.
    Shared,
}

/// The pictures of one game, from when they are opened until it is closed.
///
/// One is given only once it is asked for, and the game has drawn it since the last. The first
/// is the last one that it drew.
pub struct Pictures {
    session: Session,
    buffers: Vec<Arc<Buffer>>,
    /// The buffer of the picture asked for.
    asked: Option<Arc<Buffer>>,
}

impl Pictures {
    /// Opens the pictures of the game that is open, of a `size` or, without one, of that at
    /// which it is shown, which can change.
    pub fn open(socket: &Path, size: Option<Size>, memory: Memory) -> Result<Pictures> {
        let sides = 1..=MAX_SIDE;
        if size.is_some_and(|size| !sides.contains(&size.width) || !sides.contains(&size.height)) {
            return Err(Error::Size);
        }
        Ok(Pictures {
            session: Session::open(UnixStream::connect(socket)?, size, memory)?,
            buffers: Vec::new(),
            asked: None,
        })
    }

    /// The size of the next picture.
    pub fn size(&self) -> Size {
        self.session.size()
    }

    /// The render node of the GPU whose memory the pictures are in; none when it is shared.
    pub fn render_node(&self) -> Option<&Path> {
        self.session.render_node()
    }

    /// Asks for the next picture, unless one is asked for already.
    pub fn ask(&mut self) -> Result<()> {
        if self.asked.is_none() {
            let buffer = self.free_buffer()?;
            self.session.capture(&buffer);
            self.asked = Some(buffer);
        }
        self.session.flush()
    }

    /// The picture asked for, once it is there. It never waits: call it after [`Self::ask`],
    /// then each time the file descriptor of this value is readable.
    pub fn receive(&mut self) -> Result<Option<Picture>> {
        self.session.read()?;
        let Some(answer) = self.session.take_answer() else {
            // What it had drawn comes first.
            if self.session.is_stopped() {
                return Err(Error::GameGone);
            }
            return Ok(None);
        };
        let Some(buffer) = self.asked.take() else {
            return Ok(None);
        };
        match answer {
            Answer::Ready(time) => Ok(Some(Picture { buffer, time })),
            Answer::Stopped => Err(Error::GameGone),
            Answer::Failed => Err(Error::Failed),
            Answer::OtherBuffers => {
                // The size has changed since, or the GPU of the compositor cannot draw to
                // what this machine allocated.
                if self.session.accepts(&buffer) && !self.session.give_up_gpu() {
                    return Err(Error::Refused);
                }
                drop(buffer);
                self.ask()?;
                Ok(None)
            }
        }
    }

    /// Asks for the next picture and waits for it, for `timeout` at most if there is one.
    /// None is the end of that time; the picture then stays asked for.
    pub fn wait(&mut self, timeout: Option<Duration>) -> Result<Option<Picture>> {
        let deadline = timeout.map(|timeout| Instant::now() + timeout);
        self.ask()?;
        loop {
            if let Some(picture) = self.receive()? {
                return Ok(Some(picture));
            }
            if !wait_readable(self.as_fd(), deadline)? {
                return Ok(None);
            }
        }
    }

    /// A buffer that the compositor takes and no picture is in.
    fn free_buffer(&mut self) -> Result<Arc<Buffer>> {
        let session = &self.session;
        self.buffers.retain(|buffer| session.accepts(buffer));
        for buffer in &mut self.buffers {
            // Whoever held it, in any thread, is done reading.
            if Arc::get_mut(buffer).is_some() {
                return Ok(Arc::clone(buffer));
            }
        }
        if self.buffers.len() == MAX_BUFFERS {
            return Err(Error::BuffersInUse);
        }
        let buffer = Arc::new(self.session.allocate()?);
        self.buffers.push(Arc::clone(&buffer));
        Ok(buffer)
    }
}

/// Readable when [`Pictures::receive`] has something to do.
impl AsFd for Pictures {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.session.as_fd()
    }
}

/// Waits until `fd` is readable; false when `deadline` comes first.
fn wait_readable(fd: BorrowedFd<'_>, deadline: Option<Instant>) -> io::Result<bool> {
    loop {
        let left = deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
        let timeout = left.map(|left| Timespec {
            tv_sec: left.as_secs().try_into().unwrap_or(i64::MAX),
            tv_nsec: left.subsec_nanos().into(),
        });
        match poll(&mut [PollFd::new(&fd, PollFlags::IN)], timeout.as_ref()) {
            Ok(ready) => return Ok(ready > 0),
            Err(rustix::io::Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
    }
}

/// One picture. Its buffer is used for another one once this is dropped, in whichever thread.
pub struct Picture {
    buffer: Arc<Buffer>,
    time: Duration,
}

/// The pixels of a picture.
#[derive(Debug)]
pub enum Content<'a> {
    Gpu(&'a Dmabuf),
    /// Rows from the top, `stride` bytes apart, of 4 bytes for each pixel: blue, green, red
    /// and one without a meaning.
    Memory {
        bytes: &'a [u8],
        stride: usize,
    },
}

impl Picture {
    pub fn size(&self) -> Size {
        self.buffer.size
    }

    /// When it was shown or, as it comes before that, when it is due, on `CLOCK_MONOTONIC`.
    pub fn time(&self) -> Duration {
        self.time
    }

    pub fn content(&self) -> Content<'_> {
        self.buffer.content()
    }
}

/// A picture on its own.
pub struct Still {
    pub size: Size,
    /// Rows from the top, one after the other, of 4 bytes for each pixel: red, green, blue
    /// and 255.
    pub rgba: Vec<u8>,
    /// As [`Picture::time`] says.
    pub time: Duration,
}

/// The last picture that the open game drew, also if it is hidden or stands still; none when
/// the game has drawn none by the end of `timeout`.
pub fn still(socket: &Path, size: Option<Size>, timeout: Duration) -> Result<Option<Still>> {
    let mut pictures = Pictures::open(socket, size, Memory::Shared)?;
    let picture = pictures.wait(Some(timeout))?;
    Ok(picture.and_then(|picture| match picture.content() {
        Content::Memory { bytes, .. } => Some(Still {
            size: picture.size(),
            rgba: bytes
                .chunks_exact(4)
                .flat_map(|pixel| [pixel[2], pixel[1], pixel[0], 255])
                .collect(),
            time: picture.time(),
        }),
        Content::Gpu(_) => None,
    }))
}
