//! The end of the socket that the service holds.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use rustix::fs::Mode;
use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType};

use super::{Answer, Connection, Request, SOCKET};

/// The file that the service which runs keeps locked. The system lets go of it however the
/// service ends.
const LOCK: &str = "lock";

/// Connections that wait to be taken.
const BACKLOG: i32 = 16;

/// Between two attempts to take a connection while the machine is short of something.
const PAUSE: Duration = Duration::from_secs(1);

/// Why a service cannot take a directory of data.
#[derive(Debug, thiserror::Error)]
pub enum Unavailable {
    #[error("another home service runs on {0}")]
    Taken(PathBuf),
    #[error("the user {user}, which runs this service, may not write in {0}", user = rustix::process::geteuid())]
    NotAllowed(PathBuf),
    #[error("cannot write in {data}: {source}")]
    Write { data: PathBuf, source: io::Error },
    #[error("cannot listen on {path}: {source}")]
    Listen { path: PathBuf, source: io::Error },
}

/// The hold of a service on its directory of data, and its socket there. Dropping it removes
/// the socket and lets another service take the directory.
#[derive(Debug)]
pub struct Control {
    path: PathBuf,
    listener: UnixListener,
    _lock: File,
}

impl Control {
    /// Takes the directory `data` for this process alone.
    pub fn take(data: &Path) -> Result<Self, Unavailable> {
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(data.join(LOCK))
            .map_err(|source| match source.kind() {
                io::ErrorKind::PermissionDenied => Unavailable::NotAllowed(data.to_owned()),
                _ => Unavailable::Write {
                    data: data.to_owned(),
                    source,
                },
            })?;
        let path = data.join(SOCKET);
        let listen = |source| Unavailable::Listen {
            path: path.clone(),
            source,
        };
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(Unavailable::Taken(data.to_owned())),
            Err(TryLockError::Error(source)) => return Err(listen(source)),
        }
        // Whoever left it does not run any more, since the lock was free.
        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(listen(error)),
            _ => {}
        }
        let listener = bind(&path).map_err(listen)?;
        Ok(Self {
            path,
            listener,
            _lock: lock,
        })
    }

    /// Has `answer` answer the commands for as long as the process lives, each on a thread of
    /// its own.
    pub fn serve<F>(&self, answer: F) -> io::Result<()>
    where
        F: Fn(&mut Connection, Request) -> io::Result<()> + Clone + Send + 'static,
    {
        let listener = self.listener.try_clone()?;
        thread::Builder::new()
            .name("control".to_owned())
            .spawn(move || accept(&listener, &answer))?;
        Ok(())
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.path) {
            tracing::warn!("cannot remove {}: {error}", self.path.display());
        }
    }
}

/// Listens on a new socket at `path`, which only the account of this process can open. Linux
/// gives the file the mode of the socket, so there is no moment at which others could.
fn bind(path: &Path) -> io::Result<UnixListener> {
    let address = SocketAddrUnix::new(path)?;
    let socket = rustix::net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC,
        None,
    )?;
    rustix::fs::fchmod(&socket, Mode::RUSR | Mode::WUSR)?;
    rustix::net::bind(&socket, &address)?;
    rustix::net::listen(&socket, BACKLOG)?;
    Ok(socket.into())
}

fn accept<F>(listener: &UnixListener, answer: &F)
where
    F: Fn(&mut Connection, Request) -> io::Result<()> + Clone + Send + 'static,
{
    loop {
        let answer = answer.clone();
        let started = listener.accept().and_then(|(stream, _)| {
            let mut connection = Connection::new(stream)?;
            thread::Builder::new()
                .name("command".to_owned())
                .spawn(move || {
                    if let Err(error) = converse(&mut connection, &answer) {
                        tracing::warn!("a command got no whole answer: {error}");
                    }
                })
        });
        if let Err(error) = started {
            tracing::warn!("cannot take a command: {error}");
            thread::sleep(PAUSE);
        }
    }
}

/// Reads the request of a command and answers it.
fn converse(
    connection: &mut Connection,
    answer: impl Fn(&mut Connection, Request) -> io::Result<()>,
) -> io::Result<()> {
    match connection.receive() {
        Ok(Some(request)) => answer(connection, request),
        Ok(None) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            connection.send(&Answer::Failed {
                reason: "The home service that runs does not know this command. Restart it if it \
                         was updated since it started."
                    .to_owned(),
            })
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixStream;

    use super::super::Unanswered;
    use super::*;

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    fn refuse(connection: &mut Connection, _: Request) -> io::Result<()> {
        connection.send(&Answer::Failed {
            reason: "No".to_owned(),
        })
    }

    #[test]
    fn a_directory_has_one_service_and_frees_itself() -> Outcome {
        let data = tempfile::tempdir()?;
        let control = Control::take(data.path())?;
        let mode = fs::metadata(&control.path)?.permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let second = Control::take(data.path());
        assert!(matches!(second, Err(Unavailable::Taken(_))), "{second:?}");
        // The refused one left the socket of the first alone.
        control.serve(refuse)?;
        let answer = Connection::open(data.path())?.ask(&Request::Status)?;
        assert!(matches!(answer, Answer::Failed { .. }));

        drop(control);
        assert!(!data.path().join(SOCKET).exists());
        let third = Control::take(data.path());
        assert!(third.is_ok(), "{third:?}");
        Ok(())
    }

    #[test]
    fn a_socket_that_nobody_holds_is_replaced() -> Outcome {
        let data = tempfile::tempdir()?;
        drop(UnixListener::bind(data.path().join(SOCKET))?);
        let command = Connection::open(data.path());
        assert!(matches!(command, Err(Unanswered::NotRunning(_))));
        Control::take(data.path())?;
        Ok(())
    }

    #[test]
    fn a_command_without_a_service_says_so() -> Outcome {
        let data = tempfile::tempdir()?;
        let command = Connection::open(data.path());
        assert!(matches!(command, Err(Unanswered::NotRunning(_))));
        Ok(())
    }

    #[test]
    fn an_unknown_command_gets_a_sentence() -> Outcome {
        let data = tempfile::tempdir()?;
        let control = Control::take(data.path())?;
        control.serve(refuse)?;
        let mut stream = UnixStream::connect(&control.path)?;
        stream.write_all(b"{\"request\":\"dance\"}\n")?;
        let answer = Connection::new(stream)?.receive()?;
        assert!(
            matches!(&answer, Some(Answer::Failed { reason }) if reason.contains("does not know")),
            "{answer:?}"
        );
        Ok(())
    }
}
