//! The connection to the compositor.
//!
//! Protocol events are recorded by [`Events`] and handled by the main loop
//! after each dispatch, so the same queue serves the startup, before the
//! game host exists, and the game.

use std::io::ErrorKind;
use std::os::fd::OwnedFd;

use anyhow::Context as _;
use calloop::generic::Generic;
use calloop::{Interest, LoopHandle, Mode, PostAction};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_callback, wl_compositor, wl_registry, wl_surface};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

use crate::app::App;
use crate::libretro::{Geometry, PixelFormat};
use crate::video::{Configured, PictureSettings, Window, WindowError};

/// What the compositor said since the last dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Size of a toplevel configure; zero leaves it to the client.
    Size(i32, i32),
    /// End of a configure sequence, to acknowledge.
    Configure(u32),
    /// The frame callback fired: the compositor wants the next frame.
    FrameDone,
}

#[derive(Debug, Default)]
pub struct Events(Vec<Event>);

impl Events {
    pub fn drain(&mut self) -> std::vec::Drain<'_, Event> {
        self.0.drain(..)
    }
}

/// The main loop's side of the connection.
pub struct Wayland {
    pub connection: Connection,
    pub queue: EventQueue<Events>,
    pub events: Events,
    handle: LoopHandle<'static, App>,
    /// Requests wait for room in the socket, and the loop watches for it.
    write_watched: bool,
}

/// The connection, its queue, and the game's window.
pub struct Display {
    pub connection: Connection,
    pub queue: EventQueue<Events>,
    pub events: Events,
    pub window: Window,
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error(transparent)]
    Wayland(anyhow::Error),
    #[error(transparent)]
    Gpu(anyhow::Error),
}

impl Display {
    /// Connects, maps a fullscreen toplevel and waits for its first
    /// configure, so the window can draw when this returns.
    pub fn connect(
        app_id: &str,
        format: PixelFormat,
        geometry: Geometry,
        settings: PictureSettings,
    ) -> Result<Display, ConnectError> {
        Display::try_connect(app_id, format, geometry, settings).map_err(|error| match error {
            WindowError::Gpu(error) => ConnectError::Gpu(error),
            WindowError::Other(error) => ConnectError::Wayland(error),
        })
    }

    fn try_connect(
        app_id: &str,
        format: PixelFormat,
        geometry: Geometry,
        settings: PictureSettings,
    ) -> Result<Display, WindowError> {
        let connection = Connection::connect_to_env().context("cannot reach the compositor")?;
        let (globals, mut queue) = registry_queue_init::<Events>(&connection)
            .context("cannot list the compositor's globals")?;
        let handle = queue.handle();
        let compositor: wl_compositor::WlCompositor = globals
            .bind(&handle, 4..=6, ())
            .context("the compositor lacks wl_compositor")?;
        let wm_base: xdg_wm_base::XdgWmBase = globals
            .bind(&handle, 1..=6, ())
            .context("the compositor lacks xdg_wm_base")?;
        let surface = compositor.create_surface(&handle, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, &handle, ());
        let toplevel = xdg_surface.get_toplevel(&handle, ());
        toplevel.set_app_id(app_id.to_owned());
        toplevel.set_fullscreen(None);
        surface.commit();

        let mut events = Events::default();
        let mut requested = (0, 0);
        let serial = loop {
            queue
                .blocking_dispatch(&mut events)
                .context("the compositor connection broke")?;
            let mut serial = None;
            for event in events.drain() {
                match event {
                    Event::Size(width, height) => {
                        requested = (
                            u32::try_from(width).unwrap_or(0),
                            u32::try_from(height).unwrap_or(0),
                        );
                    }
                    Event::Configure(s) => serial = Some(s),
                    Event::FrameDone => {}
                }
            }
            if let Some(serial) = serial {
                break serial;
            }
        };
        let configured = Configured {
            surface,
            xdg_surface,
            toplevel,
            requested,
            serial,
        };
        let window = Window::new(&connection, configured, format, geometry, settings)?;
        Ok(Display {
            connection,
            queue,
            events,
            window,
        })
    }
}

/// Reads compositor events in the main loop when the connection has some.
/// Events that EGL reads while it waits for a buffer are already queued and
/// leave nothing to read: the loop dispatches them before every sleep
/// ([`App::after_dispatch`]).
pub fn insert_source(
    handle: &LoopHandle<'static, App>,
    connection: &Connection,
) -> anyhow::Result<()> {
    let fd: OwnedFd = connection
        .backend()
        .poll_fd()
        .try_clone_to_owned()
        .context("cannot watch the compositor connection")?;
    handle
        .insert_source(
            Generic::new(fd, Interest::READ, Mode::Level),
            |_, _, app| {
                app.read_wayland();
                Ok(PostAction::Continue)
            },
        )
        .map_err(|e| e.error)?;
    Ok(())
}

impl Wayland {
    pub fn new(
        connection: Connection,
        queue: EventQueue<Events>,
        events: Events,
        handle: LoopHandle<'static, App>,
    ) -> Wayland {
        Wayland {
            connection,
            queue,
            events,
            handle,
            write_watched: false,
        }
    }

    /// Sends the queued requests. A full socket is no failure: the rest
    /// goes once the compositor has read enough, when the loop sees room.
    pub fn flush(&mut self) -> anyhow::Result<()> {
        match self.connection.flush() {
            Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {
                if !self.write_watched {
                    self.watch_writable()?;
                }
                Ok(())
            }
            result => Ok(result?),
        }
    }

    fn watch_writable(&mut self) -> anyhow::Result<()> {
        // A descriptor of its own: the read watch holds the other one.
        let fd: OwnedFd = self
            .connection
            .backend()
            .poll_fd()
            .try_clone_to_owned()
            .context("cannot watch the compositor connection")?;
        self.handle
            .insert_source(
                Generic::new(fd, Interest::WRITE, Mode::Level),
                |_, _, app| Ok(app.wayland_writable()),
            )
            .map_err(|e| e.error)?;
        self.write_watched = true;
        Ok(())
    }

    /// Sends what waited for room; returns whether some still waits.
    pub fn writable(&mut self) -> anyhow::Result<bool> {
        match self.connection.flush() {
            Ok(()) => {
                self.write_watched = false;
                Ok(false)
            }
            Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => Ok(true),
            Err(error) => {
                self.write_watched = false;
                Err(error.into())
            }
        }
    }

    /// Reads what the connection holds into the queue.
    pub fn read(&mut self) -> anyhow::Result<()> {
        if let Some(guard) = self.queue.prepare_read() {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }

    /// Dispatches queued events into [`Wayland::events`]; returns how many.
    pub fn dispatch(&mut self) -> anyhow::Result<usize> {
        Ok(self.queue.dispatch_pending(&mut self.events)?)
    }

    pub fn handle(&self) -> QueueHandle<Events> {
        self.queue.handle()
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Events {
    fn event(
        _: &mut Events,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Events>,
    ) {
    }
}

delegate_noop!(Events: ignore wl_compositor::WlCompositor);
delegate_noop!(Events: ignore wl_surface::WlSurface);

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Events {
    fn event(
        _: &mut Events,
        wm_base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Events>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Events {
    fn event(
        events: &mut Events,
        _: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Events>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            events.0.push(Event::Configure(serial));
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Events {
    fn event(
        events: &mut Events,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Events>,
    ) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                events.0.push(Event::Size(width, height));
            }
            // The game's life belongs to the shell, through its unit.
            xdg_toplevel::Event::Close => tracing::info!("the compositor asked to close"),
            _ => {}
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for Events {
    fn event(
        events: &mut Events,
        _: &wl_callback::WlCallback,
        event: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Events>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            events.0.push(Event::FrameDone);
        }
    }
}
