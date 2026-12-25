//! The connection to the compositor.
//!
//! Protocol events are recorded by [`Events`] and handled by the main loop
//! after each dispatch, so the same queue serves the startup, before the
//! game host exists, and the game.

mod outputs;

use std::collections::VecDeque;
use std::io::ErrorKind;
use std::os::fd::OwnedFd;
use std::rc::Rc;

use anyhow::Context as _;
use calloop::generic::Generic;
use calloop::{Interest, LoopHandle, Mode, PostAction};
use hearth_engine::game_protocol::hearth_game_v1;
use wayland_client::backend::WaylandError;
use wayland_client::globals::GlobalList;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_callback, wl_compositor, wl_output, wl_registry, wl_seat, wl_surface, wl_touch,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

use self::outputs::Outputs;
use crate::app::App;
use crate::video::{Configured, Gpu, Presentation, SCREENS, Screen, Screens, WindowError};

/// The newest `wl_output` this client understands: version 4 names the
/// connector.
const OUTPUT_VERSION: u32 = 4;

/// What the compositor said since the last dispatch. A toplevel is named by
/// the screen of the console it shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// Size of a toplevel configure; zero leaves it to the client.
    Size {
        screen: usize,
        width: i32,
        height: i32,
    },
    /// End of a configure sequence, to acknowledge.
    Configure {
        screen: usize,
        serial: u32,
    },
    /// The frame callback fired: the compositor wants the next frame.
    FrameDone,
    /// The compositor placed a toplevel on an output, or the screen it is
    /// shown on changed: another output, one that went away, or a new geometry
    /// of it. [`Events::screen`] has the screen.
    ScreenChanged,
    Touch(Touch),
}

/// A finger on a touch screen, at a point of the toplevel it landed on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Touch {
    Down {
        screen: usize,
        id: i32,
        x: f64,
        y: f64,
    },
    Motion {
        id: i32,
        x: f64,
        y: f64,
    },
    Up {
        id: i32,
    },
    /// The compositor took every touch back.
    Cancel,
}

#[derive(Debug)]
pub struct Events {
    queue: VecDeque<Event>,
    outputs: Outputs<wl_output::WlOutput>,
    /// An output appeared and has not been described yet.
    output_appeared: bool,
    /// The touch screens of the seat, while it has any and the game uses them.
    touch: Option<wl_touch::WlTouch>,
}

impl Events {
    /// For a game of `toplevels` toplevels.
    fn new(toplevels: usize) -> Events {
        Events {
            queue: VecDeque::new(),
            outputs: Outputs::new(toplevels),
            output_appeared: false,
            touch: None,
        }
    }

    pub fn drain(&mut self) -> std::collections::vec_deque::Drain<'_, Event> {
        self.queue.drain(..)
    }

    /// The oldest event not handled yet.
    pub fn pop(&mut self) -> Option<Event> {
        self.queue.pop_front()
    }

    /// The output `toplevel` is shown on: the one its surface entered or, when
    /// the compositor has not said, the only one there is.
    pub fn screen(&self, toplevel: usize) -> Screen {
        self.outputs.screen(toplevel)
    }

    /// Whether the compositor has placed every toplevel on an output.
    pub fn placed(&self) -> bool {
        self.outputs.placed()
    }

    /// The refreshes per second of the output of screen 0, which paces the
    /// game, if known.
    pub fn refresh_rate(&self) -> Option<f64> {
        self.outputs.refresh_rate(0)
    }

    fn screen_changed(&mut self, changed: bool) {
        if changed {
            self.queue.push_back(Event::ScreenChanged);
        }
    }

    fn bind_output(
        &mut self,
        registry: &wl_registry::WlRegistry,
        name: u32,
        version: u32,
        handle: &QueueHandle<Events>,
    ) {
        let output = registry.bind::<wl_output::WlOutput, _, _>(
            name,
            version.min(OUTPUT_VERSION),
            handle,
            name,
        );
        self.outputs.add(name, output);
    }

    /// Forgets an output that went away, and releases it where the protocol
    /// allows.
    fn remove_output(&mut self, name: u32) {
        let Some(output) = self.outputs.remove(name) else {
            return;
        };
        if output.version() >= wl_output::REQ_RELEASE_SINCE {
            output.release();
        }
        let changed = self.outputs.changed();
        self.screen_changed(changed);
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

/// The connection, its queue, and a toplevel for each screen of the console
/// that cannot draw yet.
pub struct Toplevels {
    connection: Connection,
    queue: EventQueue<Events>,
    events: Events,
    configured: Vec<Configured>,
}

/// The connection, its queue, and the game's windows.
pub struct Display {
    pub connection: Connection,
    pub queue: EventQueue<Events>,
    pub events: Events,
    pub screens: Screens,
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error(transparent)]
    Wayland(anyhow::Error),
    #[error(transparent)]
    Gpu(anyhow::Error),
}

impl Toplevels {
    /// Connects, creates a fullscreen toplevel for each screen of the console,
    /// of which it has two if `dual_screen`, and waits for their first
    /// configures, which tell their sizes.
    pub fn connect(app_id: &str, dual_screen: bool) -> anyhow::Result<Toplevels> {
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
        let dual = dual_screen
            .then(|| DualScreen::bind(&globals, &handle))
            .transpose()?;
        let count = if dual.is_some() { SCREENS } else { 1 };
        let mut events = Events::new(count);
        bind_outputs(&globals, &handle, &mut events);
        queue
            .roundtrip(&mut events)
            .context("the compositor connection broke")?;
        let mut toplevels: Vec<Unconfigured> = (0..count)
            .map(|screen| {
                let surface = compositor.create_surface(&handle, screen);
                let xdg_surface = wm_base.get_xdg_surface(&surface, &handle, screen);
                let toplevel = xdg_surface.get_toplevel(&handle, screen);
                toplevel.set_app_id(app_id.to_owned());
                toplevel.set_fullscreen(None);
                if let Some(dual) = &dual {
                    dual.assign(&toplevel, screen);
                }
                surface.commit();
                Unconfigured {
                    surface,
                    xdg_surface,
                    toplevel,
                    requested: (0, 0),
                    serial: None,
                }
            })
            .collect();
        while toplevels.iter().any(|toplevel| toplevel.serial.is_none()) {
            queue
                .blocking_dispatch(&mut events)
                .context("the compositor connection broke")?;
            for event in events.drain() {
                match event {
                    Event::Size {
                        screen,
                        width,
                        height,
                    } => {
                        toplevels[screen].requested = (
                            u32::try_from(width).unwrap_or(0),
                            u32::try_from(height).unwrap_or(0),
                        );
                    }
                    Event::Configure { screen, serial } => toplevels[screen].serial = Some(serial),
                    Event::FrameDone | Event::ScreenChanged | Event::Touch(_) => {}
                }
            }
        }
        let configured = toplevels
            .into_iter()
            .filter_map(Unconfigured::configured)
            .collect();
        Ok(Toplevels {
            connection,
            queue,
            events,
            configured,
        })
    }

    /// The size the compositor gave each toplevel, by screen; zero when it
    /// leaves it to the game.
    pub fn sizes(&self) -> impl Iterator<Item = (u32, u32)> {
        self.configured.iter().map(|toplevel| toplevel.requested)
    }

    /// The GPU that the compositor has its clients draw with.
    pub fn gpu(&self) -> anyhow::Result<Rc<Gpu>> {
        Gpu::new(&self.connection).map(Rc::new)
    }

    /// Sets up drawing with `gpu`, so the game can draw when this returns.
    pub fn show(self, gpu: &Rc<Gpu>, presentation: &Presentation) -> Result<Display, ConnectError> {
        let Toplevels {
            connection,
            queue,
            events,
            configured,
        } = self;
        let screens = Screens::new(gpu, configured, presentation).map_err(|error| match error {
            WindowError::Gpu(error) => ConnectError::Gpu(error),
            WindowError::Other(error) => ConnectError::Wayland(error),
        })?;
        Ok(Display {
            connection,
            queue,
            events,
            screens,
        })
    }
}

/// A toplevel that waits for its first configure.
struct Unconfigured {
    surface: wl_surface::WlSurface,
    xdg_surface: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    requested: (u32, u32),
    serial: Option<u32>,
}

impl Unconfigured {
    fn configured(self) -> Option<Configured> {
        Some(Configured {
            surface: self.surface,
            xdg_surface: self.xdg_surface,
            toplevel: self.toplevel,
            requested: self.requested,
            serial: self.serial?,
        })
    }
}

/// What the compositor has for a console with two screens, one of them a
/// touch screen.
struct DualScreen {
    game: hearth_game_v1::HearthGameV1,
}

impl DualScreen {
    fn bind(globals: &GlobalList, handle: &QueueHandle<Events>) -> anyhow::Result<DualScreen> {
        let game = globals
            .bind(handle, 1..=1, ())
            .context("the compositor lacks hearth_game_v1")?;
        // Its capabilities come and go with the touch screens.
        globals
            .bind::<wl_seat::WlSeat, _, _>(handle, 5..=7, ())
            .context("the compositor lacks wl_seat")?;
        Ok(DualScreen { game })
    }

    fn assign(&self, toplevel: &xdg_toplevel::XdgToplevel, screen: usize) {
        self.game.set_screen(toplevel, screen as u32);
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
    ///
    /// An output can appear in the same change that moves the game to it, but
    /// the compositor describes it, and says the game is on it, only once it
    /// is bound. That answer is waited for: a frame drawn before it would
    /// have the new size and settle the old screen.
    pub fn dispatch(&mut self) -> anyhow::Result<usize> {
        let mut dispatched = self.queue.dispatch_pending(&mut self.events)?;
        while std::mem::take(&mut self.events.output_appeared) {
            dispatched += self.queue.roundtrip(&mut self.events)?;
        }
        Ok(dispatched)
    }

    pub fn handle(&self) -> QueueHandle<Events> {
        self.queue.handle()
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Events {
    /// Binds an output that appears later, so that a game that started with
    /// no display can still be placed on one that is connected afterwards,
    /// and drops one that goes away.
    fn event(
        events: &mut Events,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        handle: &QueueHandle<Events>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == wl_output::WlOutput::interface().name => {
                tracing::info!("an output appeared");
                events.bind_output(registry, name, version, handle);
                events.output_appeared = true;
            }
            wl_registry::Event::GlobalRemove { name } if events.outputs.contains(name) => {
                tracing::info!("an output disappeared");
                events.remove_output(name);
            }
            _ => {}
        }
    }
}

delegate_noop!(Events: ignore wl_compositor::WlCompositor);
delegate_noop!(Events: ignore hearth_game_v1::HearthGameV1);

impl Dispatch<wl_surface::WlSurface, usize> for Events {
    fn event(
        events: &mut Events,
        _: &wl_surface::WlSurface,
        event: wl_surface::Event,
        screen: &usize,
        _: &Connection,
        _: &QueueHandle<Events>,
    ) {
        if let wl_surface::Event::Enter { output } = event {
            events.outputs.enter(*screen, output.data::<u32>().copied());
            events.queue.push_back(Event::ScreenChanged);
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Events {
    fn event(
        events: &mut Events,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        handle: &QueueHandle<Events>,
    ) {
        let wl_seat::Event::Capabilities { capabilities } = event else {
            return;
        };
        let has_touch = capabilities
            .into_result()
            .is_ok_and(|capabilities| capabilities.contains(wl_seat::Capability::Touch));
        if has_touch && events.touch.is_none() {
            events.touch = Some(seat.get_touch(handle, ()));
        } else if !has_touch && let Some(touch) = events.touch.take() {
            touch.release();
            events.queue.push_back(Event::Touch(Touch::Cancel));
        }
    }
}

impl Dispatch<wl_touch::WlTouch, ()> for Events {
    fn event(
        events: &mut Events,
        _: &wl_touch::WlTouch,
        event: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Events>,
    ) {
        let touch = match event {
            wl_touch::Event::Down {
                surface, id, x, y, ..
            } => {
                let Some(&screen) = surface.data::<usize>() else {
                    return;
                };
                Touch::Down { screen, id, x, y }
            }
            wl_touch::Event::Motion { id, x, y, .. } => Touch::Motion { id, x, y },
            wl_touch::Event::Up { id, .. } => Touch::Up { id },
            wl_touch::Event::Cancel => Touch::Cancel,
            _ => return,
        };
        events.queue.push_back(Event::Touch(touch));
    }
}

/// Binds every output the compositor has, so that the one the game is shown
/// on can be told from the others.
fn bind_outputs(globals: &GlobalList, handle: &QueueHandle<Events>, events: &mut Events) {
    let advertised: Vec<(u32, u32)> = globals.contents().with_list(|list| {
        list.iter()
            .filter(|global| global.interface == wl_output::WlOutput::interface().name)
            .map(|global| (global.name, global.version))
            .collect()
    });
    for (name, version) in advertised {
        events.bind_output(globals.registry(), name, version, handle);
    }
}

impl Dispatch<wl_output::WlOutput, u32> for Events {
    fn event(
        events: &mut Events,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Events>,
    ) {
        if let wl_output::Event::Mode {
            flags: WEnum::Value(flags),
            refresh,
            ..
        } = event
        {
            if flags.contains(wl_output::Mode::Current) {
                events.outputs.set_refresh(*name, refresh);
            }
            return;
        }
        let Some(output) = events.outputs.geometry_mut(*name) else {
            return;
        };
        match event {
            wl_output::Event::Geometry {
                subpixel,
                transform,
                ..
            } => {
                output.subpixel = subpixel.into_result().ok();
                output.transform = transform.into_result().ok();
            }
            wl_output::Event::Name { name } => output.name = Some(name),
            // The end of a change of the output: what it said applies now.
            wl_output::Event::Done => {
                let changed = events.outputs.changed();
                events.screen_changed(changed);
            }
            _ => {}
        }
    }
}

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

impl Dispatch<xdg_surface::XdgSurface, usize> for Events {
    fn event(
        events: &mut Events,
        _: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        screen: &usize,
        _: &Connection,
        _: &QueueHandle<Events>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            events.queue.push_back(Event::Configure {
                screen: *screen,
                serial,
            });
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, usize> for Events {
    fn event(
        events: &mut Events,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        screen: &usize,
        _: &Connection,
        _: &QueueHandle<Events>,
    ) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                events.queue.push_back(Event::Size {
                    screen: *screen,
                    width,
                    height,
                });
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
            events.queue.push_back(Event::FrameDone);
        }
    }
}
