//! The shell's part in the scenarios: games connect through a security
//! context it creates, and are shown when it makes them the foreground
//! (`protocols/wayland/hearth-shell-v1.xml`).

use std::collections::BTreeMap;
use std::os::fd::AsFd as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, ensure};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_output, wl_registry};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy as _, QueueHandle};
use wayland_protocols::wp::security_context::v1::client::{
    wp_security_context_manager_v1, wp_security_context_v1,
};

use super::harness::TIMEOUT;

#[allow(
    missing_docs,
    non_upper_case_globals,
    non_camel_case_types,
    clippy::all
)]
mod protocol {
    use wayland_client;
    use wayland_client::protocol::*;

    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("../../protocols/wayland/hearth-shell-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("../../protocols/wayland/hearth-shell-v1.xml");
}

use self::protocol::hearth_shell_v1;

/// The sandbox engine of game security contexts.
const SANDBOX_ENGINE: &str = "org.hearth";

/// The newest `wl_output` the shell binds: version 4 names the connector.
const OUTPUT_VERSION: u32 = 4;

#[derive(Default)]
struct State {
    /// The instance id of the last foreground event; empty for home.
    foreground: Option<String>,
    /// The outputs the compositor has, by registry name.
    outputs: BTreeMap<u32, Output>,
}

struct Output {
    proxy: wl_output::WlOutput,
    /// The connector, once the compositor said.
    connector: Option<String>,
}

impl State {
    fn bind_output(
        &mut self,
        registry: &wl_registry::WlRegistry,
        name: u32,
        version: u32,
        handle: &QueueHandle<State>,
    ) {
        let proxy = registry.bind::<wl_output::WlOutput, _, _>(
            name,
            version.min(OUTPUT_VERSION),
            handle,
            name,
        );
        self.outputs.insert(
            name,
            Output {
                proxy,
                connector: None,
            },
        );
    }

    fn output(&self, connector: &str) -> Option<&wl_output::WlOutput> {
        self.outputs
            .values()
            .find(|output| output.connector.as_deref() == Some(connector))
            .map(|output| &output.proxy)
    }
}

/// A connection to the compositor as the shell.
pub struct Shell {
    connection: Connection,
    queue: EventQueue<State>,
    globals: GlobalList,
    shell: hearth_shell_v1::HearthShellV1,
    state: State,
}

/// A game security context: games connect to its socket, and the
/// compositor stops listening on it when it is dropped.
pub struct GameSocket {
    path: PathBuf,
    _listener: UnixListener,
    _close: UnixStream,
}

impl GameSocket {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Shell {
    pub fn connect(socket: &Path) -> anyhow::Result<Shell> {
        let stream = UnixStream::connect(socket)
            .with_context(|| format!("cannot connect to {}", socket.display()))?;
        let connection = Connection::from_socket(stream)?;
        let (globals, queue) = registry_queue_init::<State>(&connection)?;
        // Events of the shell global name outputs, which must be known first.
        let outputs: Vec<(u32, u32)> = globals.contents().with_list(|list| {
            list.iter()
                .filter(|global| global.interface == wl_output::WlOutput::interface().name)
                .map(|global| (global.name, global.version))
                .collect()
        });
        let mut state = State::default();
        for (name, version) in outputs {
            state.bind_output(globals.registry(), name, version, &queue.handle());
        }
        let shell = globals.bind(&queue.handle(), 1..=1, ())?;
        let mut shell = Shell {
            connection,
            queue,
            globals,
            shell,
            state,
        };
        shell.wait("the first foreground event", |state| {
            state.foreground.is_some()
        })?;
        Ok(shell)
    }

    /// Lets games connect at `path` with instance id `instance_id`.
    pub fn create_game_socket(
        &mut self,
        path: &Path,
        instance_id: &str,
    ) -> anyhow::Result<GameSocket> {
        let qh = self.queue.handle();
        let manager: wp_security_context_manager_v1::WpSecurityContextManagerV1 =
            self.globals.bind(&qh, 1..=1, ())?;
        let listener = UnixListener::bind(path)?;
        let (close, close_peer) = UnixStream::pair()?;
        let context = manager.create_listener(listener.as_fd(), close_peer.as_fd(), &qh, ());
        context.set_sandbox_engine(SANDBOX_ENGINE.to_owned());
        context.set_instance_id(instance_id.to_owned());
        context.commit();
        context.destroy();
        manager.destroy();
        self.connection.flush()?;
        Ok(GameSocket {
            path: path.to_owned(),
            _listener: listener,
            _close: close,
        })
    }

    /// Makes the game `instance_id` the foreground and waits until it is.
    pub fn show_game(&mut self, instance_id: &str) -> anyhow::Result<()> {
        self.shell.show_game(instance_id.to_owned());
        self.wait(&format!("{instance_id} in the foreground"), |state| {
            state.foreground.as_deref() == Some(instance_id)
        })
    }

    /// Makes the output with this connector name the primary one, which is
    /// where the compositor places the game's screen 0, once it is known.
    pub fn set_primary_output(&mut self, connector: &str) -> anyhow::Result<()> {
        self.wait(&format!("the output {connector}"), |state| {
            state.output(connector).is_some()
        })?;
        self.shell.set_primary_output(self.state.output(connector));
        self.connection.flush()?;
        Ok(())
    }

    fn wait(&mut self, what: &str, done: impl Fn(&State) -> bool) -> anyhow::Result<()> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            self.queue.dispatch_pending(&mut self.state)?;
            if done(&self.state) {
                return Ok(());
            }
            self.connection.flush()?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            ensure!(
                !remaining.is_zero(),
                "{what} did not happen within {TIMEOUT:?}"
            );
            let Some(guard) = self.queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let mut fds = [PollFd::new(&fd, PollFlags::IN | PollFlags::ERR)];
            let timeout = Timespec {
                tv_sec: remaining.as_secs().try_into()?,
                tv_nsec: remaining.subsec_nanos().into(),
            };
            if poll(&mut fds, Some(&timeout))? > 0 {
                match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
    }
}

impl Dispatch<hearth_shell_v1::HearthShellV1, ()> for State {
    fn event(
        state: &mut State,
        _: &hearth_shell_v1::HearthShellV1,
        event: hearth_shell_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<State>,
    ) {
        if let hearth_shell_v1::Event::Foreground { instance_id } = event {
            state.foreground = Some(instance_id);
        }
    }
}

impl Dispatch<wl_output::WlOutput, u32> for State {
    fn event(
        state: &mut State,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<State>,
    ) {
        if let wl_output::Event::Name { name: connector } = event
            && let Some(output) = state.outputs.get_mut(name)
        {
            output.connector = Some(connector);
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        state: &mut State,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        handle: &QueueHandle<State>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == wl_output::WlOutput::interface().name => {
                state.bind_output(registry, name, version, handle);
            }
            wl_registry::Event::GlobalRemove { name } => {
                state.outputs.remove(&name);
            }
            _ => {}
        }
    }
}

impl Dispatch<wp_security_context_manager_v1::WpSecurityContextManagerV1, ()> for State {
    fn event(
        _: &mut State,
        _: &wp_security_context_manager_v1::WpSecurityContextManagerV1,
        _: wp_security_context_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<State>,
    ) {
    }
}

impl Dispatch<wp_security_context_v1::WpSecurityContextV1, ()> for State {
    fn event(
        _: &mut State,
        _: &wp_security_context_v1::WpSecurityContextV1,
        _: wp_security_context_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<State>,
    ) {
    }
}
