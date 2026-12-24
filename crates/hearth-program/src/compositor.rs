//! The compositor, for an engine that shows nothing itself.

use std::io::{ErrorKind, Read as _};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;

use anyhow::Context as _;

/// A connection that only tells whether the compositor is there: it says
/// nothing to a client that asks nothing.
#[derive(Debug)]
pub struct Compositor(UnixStream);

impl Compositor {
    pub fn connect() -> anyhow::Result<Compositor> {
        let display = std::env::var_os("WAYLAND_DISPLAY").context("WAYLAND_DISPLAY is not set")?;
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default();
        let path = Path::new(&runtime).join(display);
        let stream = UnixStream::connect(&path)
            .with_context(|| format!("cannot connect to {}", path.display()))?;
        stream.set_nonblocking(true)?;
        Ok(Compositor(stream))
    }

    /// Whether the compositor is gone, once the connection is readable.
    pub fn is_gone(&self) -> bool {
        let mut ignored = [0; 256];
        match (&self.0).read(&mut ignored) {
            Ok(length) => length == 0,
            Err(error) => !matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted),
        }
    }
}

impl AsFd for Compositor {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}
