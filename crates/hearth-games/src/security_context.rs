//! The Wayland security context a game connects through (`wp_security_context_v1`).

use std::fs;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::security_context::v1::client::{
    wp_security_context_manager_v1::WpSecurityContextManagerV1,
    wp_security_context_v1::WpSecurityContextV1,
};

/// What the compositor lets a program do, which it reads in the name of the sandbox engine.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ProgramKind {
    Game,
    /// It can keep the console awake.
    App,
    /// It has a pointer, which the controller moves.
    WithPointer,
}

impl ProgramKind {
    const fn sandbox_engine(self) -> &'static str {
        match self {
            Self::Game => "org.hearth",
            Self::App => "org.hearth.app",
            Self::WithPointer => "org.hearth.pointer",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SecurityContextError {
    #[error("cannot connect to the compositor: {0}")]
    Connect(#[from] wayland_client::ConnectError),
    #[error("the compositor does not offer wp_security_context_manager_v1: {0}")]
    Unsupported(#[from] wayland_client::globals::BindError),
    #[error("Wayland connection: {0}")]
    Dispatch(#[from] wayland_client::DispatchError),
    #[error("Wayland registry: {0}")]
    Registry(#[from] wayland_client::globals::GlobalError),
    #[error("listening socket: {0}")]
    Socket(#[from] io::Error),
}

/// A committed security context. The compositor accepts connections on its socket until
/// this is dropped, which also removes the socket file.
#[derive(Debug)]
pub(crate) struct SecurityContext {
    /// Write end of the pipe whose read end the compositor watches for hang-up. A context
    /// adopted after a shell restart has none: the compositor stopped listening when the
    /// previous shell exited.
    _close: Option<OwnedFd>,
    _socket: SocketFile,
}

impl SecurityContext {
    /// Takes over the socket file of a context created by a previous shell.
    pub(crate) fn adopt(socket: PathBuf) -> Self {
        Self {
            _close: None,
            _socket: SocketFile(socket),
        }
    }

    /// Creates a context listening on `socket`, through a connection of its own to the
    /// compositor named by `WAYLAND_DISPLAY`. Blocks for one round trip.
    pub(crate) fn create(
        socket: &Path,
        kind: ProgramKind,
        app_id: &str,
        instance_id: &str,
    ) -> Result<Self, SecurityContextError> {
        let connection = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<State>(&connection)?;
        let handle = queue.handle();
        let manager: WpSecurityContextManagerV1 = globals.bind(&handle, 1..=1, ())?;

        let listener = UnixListener::bind(socket)?;
        let socket = SocketFile(socket.to_owned());
        let (close_reader, close_writer) =
            rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC).map_err(io::Error::from)?;
        let context = manager.create_listener(listener.as_fd(), close_reader.as_fd(), &handle, ());
        context.set_sandbox_engine(kind.sandbox_engine().to_owned());
        context.set_app_id(app_id.to_owned());
        context.set_instance_id(instance_id.to_owned());
        context.commit();
        context.destroy();
        manager.destroy();
        queue.roundtrip(&mut State)?;
        Ok(Self {
            _close: Some(close_writer),
            _socket: socket,
        })
    }
}

/// A socket file, removed when dropped.
#[derive(Debug)]
struct SocketFile(PathBuf);

impl Drop for SocketFile {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.0)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(path = %self.0.display(), "cannot remove a game's Wayland socket: {error}");
        }
    }
}

struct State;

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as wayland_client::Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: WpSecurityContextManagerV1);
delegate_noop!(State: WpSecurityContextV1);
