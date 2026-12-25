//! Controllers of other devices, as controllers of the console: what a
//! program that receives the state of one, from a phone's page or from
//! another Hearth, does to have it (`protocols/remote-pad.md`).
//!
//! The program `hearth-remote-pad` makes a gamepad of each [`Controller`],
//! which goes with it. It cannot make anything else, and what such a gamepad
//! may do is the compositor's to say.

mod message;
mod state;

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::{Path, PathBuf};

use rustix::net::{
    AddressFamily, RecvFlags, SendFlags, SocketAddrUnix, SocketFlags, SocketType, connect, recv,
    send, socket_with,
};

pub use message::{Kind, Labels, MESSAGE_MAX, Reply, Request};
pub use state::{Button, Buttons, State};

/// Where the program listens.
pub const SOCKET: &str = "/run/hearth-remote-pad";

/// Where the kernel puts the input devices that programs create.
const CREATED_BY_PROGRAMS: &str = "/sys/devices/virtual/input";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] io::Error),
    /// Every gamepad the console has for controllers of other devices is
    /// taken, or the kernel refused one.
    #[error("the console has no gamepad left for a controller of another device")]
    Refused,
    /// The program ended, or closed the connection on a message it refused.
    #[error("the program that makes the gamepads closed the connection")]
    Closed,
    #[error("the program that makes the gamepads sent an unknown message")]
    Protocol,
}

impl From<rustix::io::Errno> for Error {
    fn from(errno: rustix::io::Errno) -> Self {
        Self::Io(errno.into())
    }
}

/// How strongly the motors of a controller turn, from 0, still.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Vibration {
    /// The heavy motor, on the left.
    pub strong: u16,
    /// The light motor, on the right.
    pub weak: u16,
}

/// A controller of another device, which is one of the console until this is
/// dropped.
#[derive(Debug)]
pub struct Controller {
    socket: OwnedFd,
    device: PathBuf,
}

impl Controller {
    /// Connects a controller, at rest. Waits for the console to have it, a few
    /// milliseconds; nothing else here waits.
    pub fn connect(kind: Kind, labels: Labels) -> Result<Self, Error> {
        Self::connect_to(Path::new(SOCKET), kind, labels)
    }

    /// Like [`Controller::connect`], to a program that listens at `path`.
    pub fn connect_to(path: &Path, kind: Kind, labels: Labels) -> Result<Self, Error> {
        let socket = socket_with(
            AddressFamily::UNIX,
            SocketType::SEQPACKET,
            SocketFlags::CLOEXEC,
            None,
        )?;
        connect(&socket, &SocketAddrUnix::new(path)?)?;
        // A connection that a full program closed may refuse this already.
        match transmit(&socket, &Request::Connect { kind, labels }) {
            Ok(()) | Err(Error::Closed) => {}
            Err(error) => return Err(error),
        }
        match receive(&socket, RecvFlags::empty())? {
            Some(Reply::Connected { input }) => Ok(Self {
                socket,
                device: Path::new(CREATED_BY_PROGRAMS).join(format!("input{input}")),
            }),
            Some(Reply::Refused) => Err(Error::Refused),
            Some(Reply::Vibration(_)) | None => Err(Error::Protocol),
        }
    }

    /// Its gamepad in sysfs, which `hearth_controller_v1.device` gives too: it
    /// tells which controller of the console this one is.
    pub fn device(&self) -> &Path {
        &self.device
    }

    /// The controller is now in this state. A state that the program has yet
    /// to read stays before it, so no press is lost.
    pub fn set_state(&self, state: State) -> Result<(), Error> {
        transmit(&self.socket, &Request::State(state))
    }

    /// The last change of what the motors are to do since the last call, or
    /// none. [`AsFd`] gives what to poll for the next.
    pub fn vibration(&self) -> Result<Option<Vibration>, Error> {
        let mut last = None;
        loop {
            match receive(&self.socket, RecvFlags::DONTWAIT)? {
                Some(Reply::Vibration(vibration)) => last = Some(vibration),
                Some(_) => return Err(Error::Protocol),
                None => return Ok(last),
            }
        }
    }
}

impl AsFd for Controller {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }
}

fn transmit(socket: &OwnedFd, request: &Request) -> Result<(), Error> {
    let flags = SendFlags::DONTWAIT | SendFlags::NOSIGNAL;
    match send(socket, &request.encode(), flags) {
        Ok(_) => Ok(()),
        Err(rustix::io::Errno::PIPE | rustix::io::Errno::CONNRESET) => Err(Error::Closed),
        Err(errno) => Err(errno.into()),
    }
}

/// The next message, or none when there is none and `flags` say not to wait.
fn receive(socket: &OwnedFd, flags: RecvFlags) -> Result<Option<Reply>, Error> {
    let mut message = [0; MESSAGE_MAX + 1];
    let length = loop {
        match recv(socket, &mut message[..], flags) {
            Ok((length, _)) => break length,
            Err(rustix::io::Errno::INTR) => {}
            Err(rustix::io::Errno::AGAIN) => return Ok(None),
            Err(rustix::io::Errno::CONNRESET) => return Err(Error::Closed),
            Err(errno) => return Err(errno.into()),
        }
    };
    if length == 0 {
        return Err(Error::Closed);
    }
    match Reply::decode(&message[..length]) {
        Some(reply) => Ok(Some(reply)),
        None => Err(Error::Protocol),
    }
}
