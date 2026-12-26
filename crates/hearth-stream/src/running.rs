//! A session on a thread of its own, with the sockets that it was given.

use std::io::{self, ErrorKind};
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::sync::mpsc::{self, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use rustix::event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll};
use rustix::net::sockopt;

use crate::error::{self, End};
use crate::message::Reason;
use crate::peer::{Datagram, Output, Session};

/// Longest datagram that is read: more than any network of a home carries.
const LONGEST_DATAGRAM: usize = 2048;
/// What the system is asked to keep of a socket, each way, while the thread is busy: a large
/// picture.
const KEPT: usize = 1 << 20;
/// Most datagrams that are read before the session has its turn.
const AT_ONCE: usize = 64;

/// The sockets of one session.
pub struct Sockets(Vec<(SocketAddr, UdpSocket)>);

impl Sockets {
    /// Opens a socket on each of these addresses of this console, at a port that is free.
    pub fn bind(addresses: &[IpAddr]) -> error::Result<Self> {
        let bind = |&address: &IpAddr| {
            let socket = UdpSocket::bind((address, 0))?;
            socket.set_nonblocking(true)?;
            sockopt::set_socket_recv_buffer_size(&socket, KEPT)?;
            sockopt::set_socket_send_buffer_size(&socket, KEPT)?;
            Ok((socket.local_addr()?, socket))
        };
        let sockets = addresses.iter().map(bind).collect::<io::Result<_>>()?;
        Ok(Self(sockets))
    }

    /// Where the other end reaches this one, for the settings of the session.
    pub fn addresses(&self) -> Vec<SocketAddr> {
        self.0.iter().map(|(address, _)| *address).collect()
    }

    /// A datagram that is lost is asked for again, and a network that is gone is a silence.
    fn send(&self, datagram: &Datagram) {
        let from = self.0.iter().find(|(address, _)| *address == datagram.from);
        if let Some((_, socket)) = from {
            let _ = socket.send_to(&datagram.data, datagram.to);
        }
    }

    fn receive<E>(&self, mut take: impl FnMut(Datagram) -> Result<(), E>) -> Result<(), E> {
        let mut buffer = [0; LONGEST_DATAGRAM];
        for (to, socket) in &self.0 {
            for _ in 0..AT_ONCE {
                match socket.recv_from(&mut buffer) {
                    Ok((length, from)) => take(Datagram {
                        from,
                        to: *to,
                        data: buffer[..length].to_vec(),
                    })?,
                    Err(error) if error.kind() == ErrorKind::Interrupted => {}
                    // What the network says of a datagram that was sent.
                    Err(error) if error.kind() != ErrorKind::WouldBlock => {}
                    Err(_) => break,
                }
            }
        }
        Ok(())
    }
}

type Request<S> = Box<dyn FnOnce(&mut S, Instant) + Send>;

/// A session on its thread. Dropping it says goodbye to the other end, and waits until that is
/// said.
pub struct Running<S: Session + Send + 'static> {
    requests: Option<mpsc::Sender<Request<S>>>,
    wake: Arc<OwnedFd>,
    thread: Option<JoinHandle<End>>,
}

impl<S: Session + Send + 'static> Running<S> {
    /// Runs `session` on `sockets`, those that it was made for. What happens goes to `event`,
    /// on the thread of the session, which must not wait for anything there. At the end, `over`
    /// is told how.
    pub fn start(
        session: S,
        sockets: Sockets,
        event: impl FnMut(S::Event) + Send + 'static,
        over: impl FnOnce(&End) + Send + 'static,
    ) -> error::Result<Self> {
        let (requests, asked) = mpsc::channel();
        let wake = eventfd(0, EventfdFlags::NONBLOCK | EventfdFlags::CLOEXEC)
            .map(Arc::new)
            .map_err(io::Error::from)?;
        let woken = Arc::clone(&wake);
        let thread = thread::Builder::new()
            .name("play session".to_owned())
            .spawn(move || {
                let end = run(session, &sockets, &asked, &woken, event);
                over(&end);
                end
            })?;
        Ok(Self {
            requests: Some(requests),
            wake,
            thread: Some(thread),
        })
    }

    /// Asks something of the session, as `|host, now| host.picture(now, &picture)`. Nothing
    /// happens once it is over.
    pub fn ask(&self, request: impl FnOnce(&mut S, Instant) + Send + 'static) {
        if let Some(requests) = &self.requests
            && requests.send(Box::new(request)).is_ok()
        {
            self.wake();
        }
    }

    pub fn is_over(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Waits for the session to end by itself.
    pub fn wait(mut self) -> End {
        self.join()
    }

    /// Ends the session for this reason.
    pub fn leave(mut self, reason: Reason) -> End {
        self.ask(move |session, now| session.leave(now, reason));
        self.join()
    }

    fn join(&mut self) -> End {
        let thread = self.thread.take().map(JoinHandle::join);
        match thread {
            Some(Ok(end)) => end,
            _ => End::Failed("the thread of the session failed".to_owned()),
        }
    }

    fn wake(&self) {
        // It fails only when it is already awake 2^64 times over.
        let _ = rustix::io::write(&self.wake, &1_u64.to_ne_bytes());
    }
}

impl<S: Session + Send + 'static> Drop for Running<S> {
    fn drop(&mut self) {
        if self.thread.is_some() {
            // The thread takes the end of the requests for a goodbye.
            self.requests = None;
            self.wake();
            self.join();
        }
    }
}

fn run<S: Session>(
    mut session: S,
    sockets: &Sockets,
    requests: &mpsc::Receiver<Request<S>>,
    wake: &OwnedFd,
    mut event: impl FnMut(S::Event),
) -> End {
    let mut settle = |session: &mut S| {
        loop {
            match session.poll() {
                Output::Send(datagram) => sockets.send(&datagram),
                Output::Event(what) => event(what),
                Output::Wait(until) => return Ok(until),
                Output::Over(end) => return Err(end),
            }
        }
    };
    let mut turn = || {
        let until = settle(&mut session)?;
        let (network, asked) = wait(sockets, wake, until);
        let now = Instant::now();
        if asked {
            let _ = rustix::io::read(wake, &mut [0; 8]);
            loop {
                match requests.try_recv() {
                    Ok(request) => request(&mut session, now),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        session.leave(now, Reason::Left);
                        break;
                    }
                }
                settle(&mut session)?;
            }
        }
        if network {
            sockets.receive(|datagram| {
                session.receive(now, &datagram);
                settle(&mut session).map(|_| ())
            })?;
        }
        session.tick(now);
        Ok(())
    };
    loop {
        if let Err(end) = turn() {
            return end;
        }
    }
}

/// Waits for the network, for a request or for the time `until`, and tells which of the first
/// two came.
fn wait(sockets: &Sockets, wake: &OwnedFd, until: Instant) -> (bool, bool) {
    let left = until.saturating_duration_since(Instant::now());
    let left = Timespec {
        tv_sec: left.as_secs().try_into().unwrap_or(i64::MAX),
        tv_nsec: left.subsec_nanos().into(),
    };
    let mut fds: Vec<_> = sockets
        .0
        .iter()
        .map(|(_, socket)| PollFd::new(socket, PollFlags::IN))
        .chain([PollFd::new(wake, PollFlags::IN)])
        .collect();
    // A signal wakes it early, which does no harm.
    if poll(&mut fds, Some(&left)).is_err() {
        return (true, true);
    }
    let came = |fd: &PollFd<'_>| !fd.revents().is_empty();
    let asked = fds.pop().is_some_and(|fd| came(&fd));
    (fds.iter().any(came), asked)
}
