//! What an app is told while it runs, and what it asks, over the Unix socket
//! that `HEARTH_APP` names (`protocols/recipe.md`).

use std::fs;
use std::io::{ErrorKind, Read as _, Write as _};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::rc::Rc;

use anyhow::Context as _;
use hearth_engine::ControllerHints;

/// Where the app finds the socket.
pub const SOCKET: &str = "/run/hearth/app.sock";

/// The longest line an app has a reason to send, its end included.
const LINE_LIMIT: usize = 64;

/// The one connection of the app, if there is one.
#[derive(Debug)]
pub struct Link {
    hints: ControllerHints,
    connection: Option<Connection>,
}

#[derive(Debug)]
struct Connection {
    stream: Rc<UnixStream>,
    /// What came after the last whole line.
    rest: Vec<u8>,
    /// The app wants to know before it is paused.
    asked: bool,
    /// The pauses it was told of and has not answered.
    unanswered: u32,
}

/// What the app said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Nothing,
    /// It is ready for the last pause it was told of.
    Ready,
    /// This connection is closed.
    Gone,
}

impl Link {
    pub fn listen(hints: ControllerHints) -> anyhow::Result<(Link, UnixListener)> {
        let listen = || {
            fs::create_dir_all("/run/hearth")?;
            let listener = UnixListener::bind(SOCKET)?;
            listener.set_nonblocking(true)?;
            std::io::Result::Ok(listener)
        };
        let listener = listen().with_context(|| format!("cannot listen on {SOCKET}"))?;
        let link = Link {
            hints,
            connection: None,
        };
        Ok((link, listener))
    }

    /// Takes the connection that waits, in place of the one before, and tells
    /// it the values in force.
    pub fn accept(&mut self, listener: &UnixListener) -> Option<Rc<UnixStream>> {
        let (stream, _) = listener.accept().ok()?;
        stream.set_nonblocking(true).ok()?;
        self.close();
        let stream = Rc::new(stream);
        self.connection = Some(Connection {
            stream: Rc::clone(&stream),
            rest: Vec::new(),
            asked: false,
            unanswered: 0,
        });
        self.tell_hints(self.hints, None);
        self.connection.is_some().then_some(stream)
    }

    /// Reads some of what the app sent on `stream`, and never more at once: an
    /// app that does not stop writing holds up nothing else.
    pub fn read(&mut self, stream: &Rc<UnixStream>) -> Said {
        let Some(connection) = self
            .connection
            .as_mut()
            .filter(|connection| Rc::ptr_eq(&connection.stream, stream))
        else {
            return Said::Gone;
        };
        let said = match connection.read() {
            Ok(said) => said,
            Err(error)
                if matches!(error.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock) =>
            {
                Said::Nothing
            }
            Err(error) => {
                tracing::warn!("the connection of the app failed: {error}");
                Said::Gone
            }
        };
        if said == Said::Gone {
            self.close();
        }
        said
    }

    /// Tells an app that asked for it that a pause comes. Returns whether it
    /// was told.
    pub fn announce_pause(&mut self) -> bool {
        if !self.asked() || !self.tell("pause") {
            return false;
        }
        if let Some(connection) = &mut self.connection {
            connection.unanswered += 1;
        }
        true
    }

    pub fn resumed(&mut self) {
        if self.asked() {
            self.tell("resume");
        }
    }

    /// Tells the app what changed in the values it was given.
    pub fn set_hints(&mut self, hints: ControllerHints) {
        let before = std::mem::replace(&mut self.hints, hints);
        self.tell_hints(hints, Some(before));
    }

    fn tell_hints(&mut self, hints: ControllerHints, before: Option<ControllerHints>) {
        if before.is_none_or(|before| before.button_labels != hints.button_labels) {
            self.tell(&format!("button_labels {}", hints.button_labels.as_str()));
        }
        if before.is_none_or(|before| before.confirm_button != hints.confirm_button) {
            self.tell(&format!("confirm_button {}", hints.confirm_button.as_str()));
        }
    }

    fn asked(&self) -> bool {
        self.connection
            .as_ref()
            .is_some_and(|connection| connection.asked)
    }

    /// Sends a line. An app that has stopped reading loses its connection.
    fn tell(&mut self, line: &str) -> bool {
        let Some(connection) = &self.connection else {
            return false;
        };
        let told = (&*connection.stream).write_all(format!("{line}\n").as_bytes());
        if told.is_err() {
            self.close();
        }
        told.is_ok()
    }

    fn close(&mut self) {
        if let Some(connection) = self.connection.take() {
            // Its reader in the event loop then ends too.
            let _ = connection.stream.shutdown(Shutdown::Both);
        }
    }
}

impl Connection {
    fn read(&mut self) -> std::io::Result<Said> {
        let mut bytes = [0; LINE_LIMIT];
        let read = (&*self.stream).read(&mut bytes)?;
        if read == 0 {
            return Ok(Said::Gone);
        }
        self.rest.extend_from_slice(&bytes[..read]);
        let mut said = Said::Nothing;
        while let Some(end) = self.rest.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = self.rest.drain(..=end).collect();
            match &line[..end] {
                b"pause-notice" if !self.asked => self.asked = true,
                b"ready" if self.unanswered > 0 => {
                    self.unanswered -= 1;
                    if self.unanswered == 0 {
                        said = Said::Ready;
                    }
                }
                _ => return Err(ErrorKind::InvalidData.into()),
            }
        }
        if self.rest.len() >= LINE_LIMIT {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(said)
    }
}
