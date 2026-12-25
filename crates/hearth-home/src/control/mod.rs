//! How the terminal commands speak to the service that runs: over a socket in its directory
//! of data, which only its account and root can open.
//!
//! Each side writes JSON objects, one a line. A command opens a connection, asks one thing and
//! reads answers until it has the one it waits for: an exchange can take several, with more
//! from the command in between. A connection that ends before that is a service that stopped.

mod listener;

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub use listener::{Control, Unavailable};

/// The socket, in the directory of data.
const SOCKET: &str = "control.sock";

/// The longest line, its end included. A longer one ends the connection.
const LINE_LENGTH: u64 = 64 << 10;

/// How long one side waits for the other, which answers what it knows at once.
const PATIENCE: Duration = Duration::from_secs(10);

/// What a command asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "request", rename_all = "kebab-case")]
pub enum Request {
    Status,
}

/// What the service answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "kebab-case")]
pub enum Answer {
    Status(Status),
    /// The request failed, and nothing follows.
    Failed {
        /// A sentence for the person at the terminal.
        reason: String,
    },
}

/// The state of the service that runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub version: String,
    pub name: String,
    pub data: PathBuf,
    /// Bytes that it can still store.
    pub room: u64,
    pub games: Option<PathBuf>,
    /// The ranges of addresses that it answers besides the private ones.
    pub networks: Vec<String>,
}

/// Why a command got no answer.
#[derive(Debug, thiserror::Error)]
pub enum Unanswered {
    #[error("no home service runs on {0}. If its data is elsewhere, name it with --data")]
    NotRunning(PathBuf),
    #[error("only root and the account of the home service can speak to it")]
    NotAllowed,
    #[error("cannot speak to the home service: {0}")]
    Io(#[from] io::Error),
    #[error("the home service stopped before it answered")]
    Stopped,
}

/// One side of a connection.
#[derive(Debug)]
pub struct Connection {
    stream: BufReader<UnixStream>,
}

impl Connection {
    fn new(stream: UnixStream) -> io::Result<Self> {
        stream.set_read_timeout(Some(PATIENCE))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        Ok(Self {
            stream: BufReader::new(stream),
        })
    }

    /// Opens a connection to the service whose directory of data is `data`.
    pub fn open(data: &Path) -> Result<Self, Unanswered> {
        let stream =
            UnixStream::connect(data.join(SOCKET)).map_err(|error| match error.kind() {
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => {
                    Unanswered::NotRunning(data.to_owned())
                }
                io::ErrorKind::PermissionDenied => Unanswered::NotAllowed,
                _ => Unanswered::Io(error),
            })?;
        Ok(Self::new(stream)?)
    }

    /// Asks `request` and gives the first answer.
    pub fn ask(&mut self, request: &Request) -> Result<Answer, Unanswered> {
        self.send(request)?;
        self.receive()?.ok_or(Unanswered::Stopped)
    }

    /// Writes one line.
    pub fn send<T: Serialize>(&mut self, message: &T) -> io::Result<()> {
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        self.stream.get_mut().write_all(&line)
    }

    /// Reads one line, or nothing if the other side has ended the connection.
    pub fn receive<T: DeserializeOwned>(&mut self) -> io::Result<Option<T>> {
        let mut line = Vec::new();
        self.stream
            .by_ref()
            .take(LINE_LENGTH)
            .read_until(b'\n', &mut line)?;
        if line.is_empty() {
            return Ok(None);
        }
        if line.pop() != Some(b'\n') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "a line is cut short or too long",
            ));
        }
        Ok(Some(serde_json::from_slice(&line)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    fn pair() -> io::Result<(Connection, UnixStream)> {
        let (one, other) = UnixStream::pair()?;
        Ok((Connection::new(one)?, other))
    }

    #[test]
    fn a_connection_carries_several_answers_to_one_request() -> Outcome {
        let (mut command, other) = pair()?;
        let mut service = Connection::new(other)?;
        command.send(&Request::Status)?;
        assert_eq!(service.receive()?, Some(Request::Status));
        let answers = ["one", "two\nlines"].map(|reason| Answer::Failed {
            reason: reason.to_owned(),
        });
        for answer in &answers {
            service.send(answer)?;
        }
        drop(service);
        for answer in answers {
            assert_eq!(command.receive()?, Some(answer));
        }
        assert_eq!(command.receive::<Answer>()?, None);
        Ok(())
    }

    #[test]
    fn a_line_is_an_object_that_names_what_it_is() -> Outcome {
        assert_eq!(
            serde_json::to_string(&Request::Status)?,
            r#"{"request":"status"}"#
        );
        let answer = Answer::Failed {
            reason: "No".to_owned(),
        };
        assert_eq!(
            serde_json::to_string(&answer)?,
            r#"{"answer":"failed","reason":"No"}"#
        );
        Ok(())
    }

    #[test]
    fn a_line_that_is_not_whole_or_not_known_is_an_error() -> Outcome {
        for line in [
            r#"{"request":"status"}"#,
            "{\"request\":\"dance\"}\n",
            "\n",
            "\u{fffd}\n",
        ] {
            let (mut service, mut command) = pair()?;
            command.write_all(line.as_bytes())?;
            drop(command);
            assert!(service.receive::<Request>().is_err(), "{line:?}");
        }
        Ok(())
    }

    #[test]
    fn a_line_without_end_is_not_kept() -> Outcome {
        let (mut service, mut command) = pair()?;
        let writer = std::thread::spawn(move || command.write_all(&vec![b' '; 1 << 20]));
        assert!(service.receive::<Request>().is_err());
        drop(service);
        assert!(writer.join().is_ok_and(|written| written.is_err()));
        Ok(())
    }
}
