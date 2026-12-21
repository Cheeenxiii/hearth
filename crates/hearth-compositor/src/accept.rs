//! Listening sockets that survive failed accepts.
//!
//! Smithay's listening sources return accept errors to the event loop, which
//! would stop the compositor. Instead each failure is handled by its kind:
//! a connection that failed on its own (the client left before it was
//! accepted) is skipped; a socket that can no longer accept (shut down by
//! another holder of its descriptor, as the shell can do with a security
//! context's) is dropped; any other failure, such as exhausted descriptors,
//! pauses the listener briefly, since the socket stays readable and would
//! fail again at once.

use std::time::Duration;

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{EventSource, Poll, PostAction, Readiness, Token, TokenFactory};
use smithay::reexports::rustix::io::Errno;

/// How long a listener stops accepting after a failed accept.
const PAUSE: Duration = Duration::from_millis(100);

/// Wraps a listening source; see the module documentation.
#[derive(Debug)]
pub struct Resilient<S> {
    inner: S,
    name: &'static str,
    inner_registered: bool,
    pause: Option<Timer>,
}

impl<S> Resilient<S> {
    pub fn new(inner: S, name: &'static str) -> Resilient<S> {
        Resilient {
            inner,
            name,
            inner_registered: false,
            pause: None,
        }
    }
}

impl<S> EventSource for Resilient<S>
where
    S: EventSource<Error = std::io::Error>,
{
    type Event = S::Event;
    type Metadata = S::Metadata;
    type Ret = S::Ret;
    type Error = std::io::Error;

    fn process_events<F>(
        &mut self,
        readiness: Readiness,
        token: Token,
        callback: F,
    ) -> Result<PostAction, Self::Error>
    where
        F: FnMut(Self::Event, &mut Self::Metadata) -> Self::Ret,
    {
        if let Some(pause) = &mut self.pause {
            let mut resumed = false;
            pause.process_events(readiness, token, |_, _| {
                resumed = true;
                TimeoutAction::Drop
            })?;
            if resumed {
                self.pause = None;
                tracing::info!(listener = self.name, "accepting again");
                return Ok(PostAction::Reregister);
            }
            return Ok(PostAction::Continue);
        }
        let error = match self.inner.process_events(readiness, token, callback) {
            Ok(action) => return Ok(action),
            Err(error) => error,
        };
        match Failure::of(&error) {
            Failure::Connection => {
                tracing::debug!(listener = self.name, %error, "a client left before it was accepted");
                Ok(PostAction::Continue)
            }
            Failure::Socket => {
                tracing::warn!(listener = self.name, %error, "the socket cannot accept any more; closing it");
                Ok(PostAction::Remove)
            }
            Failure::Transient => {
                tracing::warn!(listener = self.name, %error, "cannot accept a client; pausing");
                self.pause = Some(Timer::from_duration(PAUSE));
                Ok(PostAction::Reregister)
            }
        }
    }

    fn register(
        &mut self,
        poll: &mut Poll,
        token_factory: &mut TokenFactory,
    ) -> calloop::Result<()> {
        match &mut self.pause {
            Some(pause) => pause.register(poll, token_factory),
            None => {
                self.inner.register(poll, token_factory)?;
                self.inner_registered = true;
                Ok(())
            }
        }
    }

    fn reregister(
        &mut self,
        poll: &mut Poll,
        token_factory: &mut TokenFactory,
    ) -> calloop::Result<()> {
        self.unregister(poll)?;
        self.register(poll, token_factory)
    }

    fn unregister(&mut self, poll: &mut Poll) -> calloop::Result<()> {
        if self.inner_registered {
            self.inner.unregister(poll)?;
            self.inner_registered = false;
        }
        if let Some(pause) = &mut self.pause {
            pause.unregister(poll)?;
        }
        Ok(())
    }
}

/// What a failed accept means for the listener.
enum Failure {
    /// The pending connection failed; the next one may succeed.
    Connection,
    /// The listening socket itself is no longer usable.
    Socket,
    /// Anything else, such as exhausted resources: retry after a pause.
    Transient,
}

impl Failure {
    fn of(error: &std::io::Error) -> Failure {
        let Some(errno) = error.raw_os_error().map(Errno::from_raw_os_error) else {
            return Failure::Transient;
        };
        if [Errno::CONNABORTED, Errno::PROTO, Errno::PERM, Errno::INTR].contains(&errno) {
            Failure::Connection
        } else if [Errno::INVAL, Errno::BADF, Errno::NOTSOCK].contains(&errno) {
            Failure::Socket
        } else {
            Failure::Transient
        }
    }
}
