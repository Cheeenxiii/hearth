//! A minimal Wayland client: follows the globals, reads the seat
//! capabilities and the outputs, and shows a fullscreen toplevel filled with
//! one colour from shared memory.

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;

use anyhow::{Context, ensure};
use rustix::fs::{MemfdFlags, memfd_create};
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_output, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

use crate::harness::{SOCKET_NAME, TIMEOUT};

/// Events the client has received.
#[derive(Debug, Default)]
pub struct ClientState {
    pub seat_capabilities: Option<wl_seat::Capability>,
    pub configure_serial: Option<u32>,
    pub toplevel_size: (i32, i32),
    pub toplevel_states: Vec<xdg_toplevel::State>,
    /// Names of the globals the compositor has withdrawn.
    pub removed_globals: Vec<u32>,
    /// Outputs bound with `Client::bind_outputs`, in binding order.
    pub outputs: Vec<OutputInfo>,
}

/// What a client learns about one `wl_output`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct OutputInfo {
    pub name: String,
    pub transform: Option<wl_output::Transform>,
    /// Size of the mode flagged current, in the panel's native orientation.
    pub current_mode: Option<(i32, i32)>,
}

/// A connection to the compositor, with its globals.
pub struct Client {
    pub queue: EventQueue<ClientState>,
    pub state: ClientState,
    globals_list: GlobalList,
}

impl Client {
    pub fn connect(runtime_dir: &Path) -> anyhow::Result<Client> {
        let stream = UnixStream::connect(runtime_dir.join(SOCKET_NAME))
            .with_context(|| format!("cannot connect to {SOCKET_NAME}"))?;
        // A compositor that stops answering makes blocking reads fail
        // instead of hanging the suite.
        stream.set_read_timeout(Some(TIMEOUT))?;
        let connection = Connection::from_socket(stream)?;
        let (globals_list, queue) = registry_queue_init::<ClientState>(&connection)?;
        Ok(Client {
            queue,
            state: ClientState::default(),
            globals_list,
        })
    }

    /// Number of globals currently advertised for `interface`.
    pub fn count(&self, interface: &str) -> usize {
        self.globals_list
            .contents()
            .with_list(|globals| globals.iter().filter(|g| g.interface == interface).count())
    }

    /// Binds every advertised `wl_output` and returns what each announces.
    pub fn bind_outputs(&mut self) -> anyhow::Result<Vec<OutputInfo>> {
        let qh = self.queue.handle();
        let names: Vec<(u32, u32)> = self.globals_list.contents().with_list(|globals| {
            globals
                .iter()
                .filter(|g| g.interface == "wl_output")
                .map(|g| (g.name, g.version))
                .collect()
        });
        self.state.outputs.clear();
        for (index, (name, version)) in names.into_iter().enumerate() {
            self.state.outputs.push(OutputInfo::default());
            let _output: wl_output::WlOutput =
                self.globals_list
                    .registry()
                    .bind(name, version.min(4), &qh, index);
        }
        self.roundtrip()?;
        Ok(self.state.outputs.clone())
    }

    pub fn roundtrip(&mut self) -> anyhow::Result<()> {
        self.queue.roundtrip(&mut self.state)?;
        Ok(())
    }

    /// Binds the seat and returns the capabilities it announces.
    pub fn seat_capabilities(&mut self) -> anyhow::Result<wl_seat::Capability> {
        let _seat: wl_seat::WlSeat = self.globals_list.bind(&self.queue.handle(), 1..=7, ())?;
        self.roundtrip()?;
        self.state
            .seat_capabilities
            .context("the seat announced no capabilities")
    }

    /// Creates a toplevel, waits for its first configure and fills it with
    /// `rgb`. The window lives as long as the returned value.
    pub fn show_toplevel(mut self, rgb: [u8; 3]) -> anyhow::Result<Window> {
        let qh = self.queue.handle();
        let compositor: wl_compositor::WlCompositor = self.globals_list.bind(&qh, 1..=4, ())?;
        let shm: wl_shm::WlShm = self.globals_list.bind(&qh, 1..=1, ())?;
        let wm_base: xdg_wm_base::XdgWmBase = self.globals_list.bind(&qh, 1..=5, ())?;

        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        surface.commit();
        self.roundtrip()?;
        let serial = self
            .state
            .configure_serial
            .context("no configure after the initial commit")?;
        xdg_surface.ack_configure(serial);

        let (width, height) = self.state.toplevel_size;
        ensure!(
            width > 0 && height > 0,
            "configured with size {width}x{height}"
        );
        let stride = width * 4;
        let pixel = [rgb[2], rgb[1], rgb[0], 0xff];
        let pixels: Vec<u8> = pixel
            .iter()
            .copied()
            .cycle()
            .take((stride * height) as usize)
            .collect();
        let fd = memfd_create("hearth-level2", MemfdFlags::CLOEXEC)?;
        let mut file = File::from(fd);
        file.write_all(&pixels)?;
        let pool = shm.create_pool(file.as_fd(), stride * height, &qh, ());
        let buffer =
            pool.create_buffer(0, width, height, stride, wl_shm::Format::Xrgb8888, &qh, ());

        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, width, height);
        surface.commit();
        self.roundtrip()?;

        Ok(Window {
            client: self,
            _objects: (surface, xdg_surface, toplevel, pool, buffer, file),
        })
    }
}

/// A mapped toplevel and the connection that keeps it alive.
pub struct Window {
    pub client: Client,
    _objects: (
        wl_surface::WlSurface,
        xdg_surface::XdgSurface,
        xdg_toplevel::XdgToplevel,
        wl_shm_pool::WlShmPool,
        wl_buffer::WlBuffer,
        File,
    ),
}

impl Window {
    pub fn size(&self) -> (i32, i32) {
        self.client.state.toplevel_size
    }

    pub fn is_fullscreen(&self) -> bool {
        self.client
            .state
            .toplevel_states
            .contains(&xdg_toplevel::State::Fullscreen)
    }
}

/// `GlobalListContents` tracks the globals itself; the client also records
/// which ones were withdrawn.
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ClientState {
    fn event(
        state: &mut Self,
        _: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::GlobalRemove { name } = event {
            state.removed_globals.push(name);
        }
    }
}

impl Dispatch<wl_output::WlOutput, usize> for ClientState {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(info) = state.outputs.get_mut(*index) else {
            return;
        };
        match event {
            wl_output::Event::Geometry {
                transform: WEnum::Value(transform),
                ..
            } => info.transform = Some(transform),
            wl_output::Event::Mode {
                flags: WEnum::Value(flags),
                width,
                height,
                ..
            } if flags.contains(wl_output::Mode::Current) => {
                info.current_mode = Some((width, height));
            }
            wl_output::Event::Name { name } => info.name = name,
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for ClientState {
    fn event(
        state: &mut Self,
        _: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capabilities),
        } = event
        {
            state.seat_capabilities = Some(capabilities);
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for ClientState {
    fn event(
        _: &mut Self,
        wm_base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for ClientState {
    fn event(
        state: &mut Self,
        _: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            state.configure_serial = Some(serial);
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for ClientState {
    fn event(
        state: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Configure {
            width,
            height,
            states,
        } = event
        {
            state.toplevel_size = (width, height);
            state.toplevel_states = states
                .chunks_exact(4)
                .filter_map(|c| {
                    let value = u32::from_ne_bytes([c[0], c[1], c[2], c[3]]);
                    xdg_toplevel::State::try_from(value).ok()
                })
                .collect();
        }
    }
}

macro_rules! ignore_events {
    ($($proxy:ty),* $(,)?) => {
        $(
            impl Dispatch<$proxy, ()> for ClientState {
                fn event(
                    _: &mut Self,
                    _: &$proxy,
                    _: <$proxy as wayland_client::Proxy>::Event,
                    _: &(),
                    _: &Connection,
                    _: &QueueHandle<Self>,
                ) {
                }
            }
        )*
    };
}

ignore_events!(
    wl_compositor::WlCompositor,
    wl_shm::WlShm,
    wl_shm_pool::WlShmPool,
    wl_buffer::WlBuffer,
    wl_surface::WlSurface,
);
