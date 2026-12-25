//! A Wayland client for the scenarios: follows the globals, the seat and the
//! outputs, shows toplevels filled with one colour from shared memory, and
//! speaks `hearth_shell_v1` or `hearth_game_v1` when it is the shell or a
//! game.

pub mod text;

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, bail, ensure};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{MemfdFlags, memfd_create};
use tempfile::TempDir;
use wayland_client::backend::protocol::ProtocolError;
use wayland_client::backend::{ReadEventsGuard, WaylandError};
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_registry,
    wl_seat, wl_shm, wl_shm_pool, wl_subcompositor, wl_subsurface, wl_surface, wl_touch,
};
use wayland_client::{
    Connection, Dispatch, DispatchError, EventQueue, Proxy, QueueHandle, WEnum, backend::ObjectId,
};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1, ext_idle_notifier_v1,
};
use wayland_protocols::wp::idle_inhibit::zv1::client::{
    zwp_idle_inhibit_manager_v1, zwp_idle_inhibitor_v1,
};
use wayland_protocols::wp::security_context::v1::client::{
    wp_security_context_manager_v1, wp_security_context_v1,
};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols::xdg::decoration::zv1::client::{
    zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1,
};
use wayland_protocols::xdg::shell::client::{
    xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base,
};

use self::text::TextEvent;
use crate::harness::{SOCKET_NAME, TIMEOUT};
use crate::protocols::hearth_game::hearth_game_v1;
use crate::protocols::hearth_shell::{
    hearth_controller_input_v1, hearth_controller_v1, hearth_display_v1, hearth_shell_v1,
};

pub use crate::protocols::hearth_shell::hearth_controller_input_v1::{Axis, Button};
pub use crate::protocols::hearth_shell::hearth_controller_v1::ConnectionType;
pub use crate::protocols::hearth_shell::hearth_shell_v1::{
    Action, ButtonLabels, ConfirmChoice, ConfirmPlace, Role, SystemKey,
};

/// What the shell has been told, in arrival order.
#[derive(Debug, Clone, PartialEq)]
pub enum ShellEvent {
    /// The enabled displays and the primary one, by connector, in answer to
    /// the request `serial`.
    OutputConfiguration {
        serial: u32,
        enabled: Vec<String>,
        primary: Option<String>,
    },
    /// The primary output, by name.
    PrimaryOutput(String),
    /// An output, by name, reached `level`.
    OutputLevel {
        output: String,
        level: f64,
    },
    /// The compositor holds a frame on an output, by name.
    RetainedFrame(String),
    ConfirmButton(ConfirmPlace),
    ButtonLabels(ButtonLabels),
    Foreground(String),
    GameMapped(String),
    GameGone(String),
    Action {
        action: Action,
        pressed: bool,
    },
    SystemKey {
        key: SystemKey,
        pressed: bool,
    },
    /// An event of the controller object created for controller `id`.
    Controller {
        id: u32,
        event: ControllerEvent,
    },
    ControllersInterrupted,
    ControllersDone,
    Keyboard {
        id: u32,
        syspath: String,
    },
    KeyboardRemoved {
        id: u32,
    },
    PrimaryTouch {
        present: bool,
    },
}

/// What a controller object has been told.
#[derive(Debug, Clone, PartialEq)]
pub enum ControllerEvent {
    /// The object was created, announcing the controller.
    Created,
    Name(String),
    Connection(ConnectionType),
    Device(String),
    ButtonLabels(ButtonLabels),
    Player(u32),
    Active,
    Removed,
}

/// What the shell has been told of one display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayInfo {
    pub id: u32,
    pub connector: String,
    pub built_in: bool,
    /// Make, model and serial.
    pub identity: Option<[String; 3]>,
    pub removed: bool,
}

/// What a raw input stream has been told, in arrival order.
#[derive(Debug, Clone, PartialEq)]
pub enum InputEvent {
    ConfirmButton(ConfirmPlace),
    Button { button: Button, pressed: bool },
    Axis { axis: Axis, value: f64 },
    Ended,
}

/// What a client has learned about one popup.
#[derive(Debug, Default, Clone)]
pub struct PopupInfo {
    /// The initial configure has arrived.
    pub configured: bool,
    /// Where the compositor put it (x, y, width, height), relative to its
    /// parent.
    pub rect: (i32, i32, i32, i32),
    pub dismissed: bool,
}

/// What a client has learned about one toplevel.
#[derive(Debug, Default, Clone)]
pub struct ToplevelInfo {
    /// The initial configure has arrived.
    pub configured: bool,
    pub size: (i32, i32),
    pub states: Vec<xdg_toplevel::State>,
    /// Who draws the decoration, once the last decoration object was told.
    pub decoration: Option<zxdg_toplevel_decoration_v1::Mode>,
    /// Configure sequences received.
    pub configures: u32,
    /// Frame callbacks requested with `Client::request_frame` that have
    /// completed.
    pub frames: u32,
}

impl ToplevelInfo {
    pub fn is_fullscreen(&self) -> bool {
        self.has(xdg_toplevel::State::Fullscreen)
    }

    pub fn is_activated(&self) -> bool {
        self.has(xdg_toplevel::State::Activated)
    }

    pub fn is_suspended(&self) -> bool {
        self.has(xdg_toplevel::State::Suspended)
    }

    fn has(&self, state: xdg_toplevel::State) -> bool {
        self.states.contains(&state)
    }
}

/// Keyboard focus moving to or from a surface, or a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyboardEvent {
    Enter(ObjectId),
    Leave(ObjectId),
    /// A key pressed or released, by its evdev code.
    Key(u32),
}

/// An event of `wl_touch`, with positions relative to the surface touched.
#[derive(Debug, Clone, PartialEq)]
pub enum TouchEvent {
    Down {
        surface: ObjectId,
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
    Frame,
    Cancel,
}

/// An event of `wl_pointer`, with positions relative to the surface under it.
#[derive(Debug, Clone, PartialEq)]
pub enum PointerEvent {
    Enter {
        surface: ObjectId,
        x: f64,
        y: f64,
    },
    Leave(ObjectId),
    Motion {
        x: f64,
        y: f64,
    },
    /// A button, by its evdev code.
    Button {
        code: u32,
        pressed: bool,
    },
    Frame,
}

/// A global that appeared, by interface, or was withdrawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GlobalEvent {
    Added(String),
    Removed,
}

/// A surface entering or leaving the output named `output`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SurfaceOutputEvent {
    Enter(String),
    Leave(String),
}

/// Events the client has received.
#[derive(Debug, Default)]
pub struct ClientState {
    pub seat_capabilities: Option<wl_seat::Capability>,
    /// What became of the compositor's globals since the client connected.
    pub global_events: Vec<GlobalEvent>,
    /// Outputs bound with `Client::bind_outputs`, in binding order.
    pub outputs: Vec<OutputInfo>,
    /// The answers to `Client::count_frames`.
    game_frames: Vec<u32>,
    /// The display a game is told it is shown on.
    pub display_size: Option<(u32, u32)>,
    /// Toplevels created with `Client::create_window`, in creation order.
    pub toplevels: Vec<ToplevelInfo>,
    popups: Vec<PopupInfo>,
    pub shell_events: Vec<ShellEvent>,
    /// Which controller each `Action` of `shell_events` came from, by id.
    pub action_sources: Vec<Option<u32>>,
    /// The displays the shell was given, in the order it was.
    pub displays: Vec<DisplayInfo>,
    /// Events of the raw input streams, in arrival order.
    pub input_events: Vec<InputEvent>,
    /// The objects of `displays`, in the same order.
    display_objects: Vec<hearth_display_v1::HearthDisplayV1>,
    /// The controller objects the shell was given, by the id of their
    /// controller.
    controllers: Vec<(u32, hearth_controller_v1::HearthControllerV1)>,
    /// `wl_keyboard` focus and key events, in arrival order.
    pub keyboard_events: Vec<KeyboardEvent>,
    /// `wl_touch` events, in arrival order.
    pub touch_events: Vec<TouchEvent>,
    /// `wl_pointer` events, in arrival order.
    pointer_events: Vec<PointerEvent>,
    /// The serial of the last `wl_pointer.enter`.
    pointer_enter: u32,
    /// Events of the text input and the input method, in arrival order.
    pub text_events: Vec<TextEvent>,
    /// Whether the player is idle, for the notification last asked for.
    pub is_idle: bool,
    /// The last `hearth_shell_v1.app_plays`.
    pub app_plays: bool,
    /// `wl_surface` enter and leave events, in arrival order: the surface,
    /// whether it entered, and the index in `outputs` of the output.
    surface_output_events: Vec<(ObjectId, bool, usize)>,
    /// Highest `Client::roundtrip` serial the compositor has answered.
    synced: u64,
}

/// What a client learns about one `wl_output`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct OutputInfo {
    pub name: String,
    pub transform: Option<wl_output::Transform>,
    /// Size of the mode flagged current, in the panel's native orientation.
    pub current_mode: Option<(i32, i32)>,
}

/// What a window shows.
#[derive(Debug, Clone, Copy)]
pub enum Fill {
    /// Every pixel is this colour, opaque.
    Opaque([u8; 3]),
    /// As `Opaque`, in a format with an alpha channel. smithay's Pixman
    /// renderer blends no other: a translucent surface without alpha
    /// replaces what is under it.
    OpaqueWithAlpha([u8; 3]),
    /// Every pixel is fully transparent: the window is mapped, and shows
    /// what is behind it.
    Transparent,
}

/// How a window is created and mapped.
#[derive(Debug, Clone, Copy)]
pub struct WindowSpec<'a> {
    pub fill: Fill,
    /// The `hearth_shell_v1` role, for the shell's windows.
    pub role: Option<Role>,
    /// The opacity of the black under it, for an overlay.
    pub dim: f64,
    /// The output to be fullscreen on, by name.
    pub output: Option<&'a str>,
    /// The `hearth_game_v1` screen, for a game's windows.
    pub screen: Option<u32>,
    /// The size of a window that is not fullscreen.
    pub windowed: Option<(i32, i32)>,
}

impl<'a> WindowSpec<'a> {
    pub fn new(fill: Fill) -> WindowSpec<'a> {
        WindowSpec {
            fill,
            role: None,
            dim: 0.0,
            output: None,
            screen: None,
            windowed: None,
        }
    }

    pub fn opaque(rgb: [u8; 3]) -> WindowSpec<'a> {
        WindowSpec::new(Fill::Opaque(rgb))
    }

    pub fn role(mut self, role: Role) -> WindowSpec<'a> {
        self.role = Some(role);
        self
    }

    pub fn dim(mut self, dim: f64) -> WindowSpec<'a> {
        self.dim = dim;
        self
    }

    pub fn on_output(mut self, output: &'a str) -> WindowSpec<'a> {
        self.output = Some(output);
        self
    }

    pub fn screen(mut self, screen: u32) -> WindowSpec<'a> {
        self.screen = Some(screen);
        self
    }

    pub fn windowed(mut self, width: i32, height: i32) -> WindowSpec<'a> {
        self.windowed = Some((width, height));
        self
    }
}

/// A toplevel of a client.
pub struct Window {
    index: usize,
    pub surface: wl_surface::WlSurface,
    pub toplevel: xdg_toplevel::XdgToplevel,
    xdg_surface: xdg_surface::XdgSurface,
}

/// A subsurface of a toplevel; it goes with the client.
pub struct Subsurface {
    pub surface: wl_surface::WlSurface,
    subsurface: wl_subsurface::WlSubsurface,
}

/// A popup of a toplevel.
pub struct Popup {
    pub surface: wl_surface::WlSurface,
    xdg_surface: xdg_surface::XdgSurface,
    popup: xdg_popup::XdgPopup,
    index: PopupIndex,
}

/// Names a popup in the events of its objects.
#[derive(Clone, Copy)]
struct PopupIndex(usize);

/// A security context the shell created: games connect to its socket, and
/// the compositor stops listening on it when it is dropped.
pub struct GameSocket {
    path: PathBuf,
    _dir: TempDir,
    _close: UnixStream,
}

impl GameSocket {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

struct Globals {
    compositor: wl_compositor::WlCompositor,
    subcompositor: wl_subcompositor::WlSubcompositor,
    shm: wl_shm::WlShm,
    wm_base: xdg_wm_base::XdgWmBase,
}

/// A connection to the compositor, with its globals.
pub struct Client {
    connection: Connection,
    queue: EventQueue<ClientState>,
    pub state: ClientState,
    globals_list: GlobalList,
    globals: Globals,
    shell: Option<hearth_shell_v1::HearthShellV1>,
    game: Option<hearth_game_v1::HearthGameV1>,
    /// Bound outputs with their global names, in binding order, which is
    /// the order of `ClientState::outputs`.
    outputs: Vec<(u32, wl_output::WlOutput)>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    touch: Option<wl_touch::WlTouch>,
    pointer: Option<wl_pointer::WlPointer>,
    input: Option<hearth_controller_input_v1::HearthControllerInputV1>,
    syncs: u64,
}

impl Client {
    /// Connects to the compositor's main socket, as the shell.
    pub fn connect(runtime_dir: &Path) -> anyhow::Result<Client> {
        Client::connect_to(&runtime_dir.join(SOCKET_NAME))
    }

    /// Connects to the socket at `path`: the main one, or a game's.
    pub fn connect_to(path: &Path) -> anyhow::Result<Client> {
        let stream = UnixStream::connect(path)
            .with_context(|| format!("cannot connect to {}", path.display()))?;
        let connection = Connection::from_socket(stream)?;
        let (globals_list, queue) = registry_queue_init::<ClientState>(&connection)?;
        let qh = queue.handle();
        let globals = Globals {
            compositor: globals_list.bind(&qh, 1..=4, ())?,
            subcompositor: globals_list.bind(&qh, 1..=1, ())?,
            shm: globals_list.bind(&qh, 1..=1, ())?,
            wm_base: globals_list.bind(&qh, 1..=7, ())?,
        };
        Ok(Client {
            connection,
            queue,
            state: ClientState::default(),
            globals_list,
            globals,
            shell: None,
            game: None,
            outputs: Vec::new(),
            keyboard: None,
            touch: None,
            pointer: None,
            input: None,
            syncs: 0,
        })
    }

    /// Number of globals currently advertised for `interface`.
    pub fn count(&self, interface: &str) -> usize {
        self.globals_list
            .contents()
            .with_list(|globals| globals.iter().filter(|g| g.interface == interface).count())
    }

    /// Binds every `wl_output` advertised by now and not bound yet, and
    /// returns what every output bound so far announces, those of
    /// unplugged outputs included.
    pub fn bind_outputs(&mut self) -> anyhow::Result<Vec<OutputInfo>> {
        self.roundtrip()?;
        let qh = self.queue.handle();
        let bound: Vec<u32> = self.outputs.iter().map(|(name, _)| *name).collect();
        let names: Vec<(u32, u32)> = self.globals_list.contents().with_list(|globals| {
            globals
                .iter()
                .filter(|g| g.interface == "wl_output" && !bound.contains(&g.name))
                .map(|g| (g.name, g.version))
                .collect()
        });
        if !names.is_empty() {
            for (name, version) in names {
                let index = self.state.outputs.len();
                self.state.outputs.push(OutputInfo::default());
                let output = self
                    .globals_list
                    .registry()
                    .bind(name, version.min(4), &qh, index);
                self.outputs.push((name, output));
            }
            self.roundtrip()?;
        }
        Ok(self.state.outputs.clone())
    }

    /// The `wl_surface` enter and leave events of `surface`, in arrival
    /// order. Only outputs bound with `Client::bind_outputs` are announced.
    pub fn output_events(&self, surface: &wl_surface::WlSurface) -> Vec<SurfaceOutputEvent> {
        self.state.output_events(surface)
    }

    /// Waits until the compositor has processed everything sent so far.
    pub fn roundtrip(&mut self) -> anyhow::Result<()> {
        self.syncs += 1;
        let serial = self.syncs;
        self.connection.display().sync(&self.queue.handle(), serial);
        self.wait_for("a roundtrip", |state| state.synced >= serial)
    }

    /// Sends what is pending and returns the protocol error the compositor
    /// posts.
    ///
    /// Nothing is sent after the offending requests: the compositor closes
    /// the connection once it has posted the error, and a write to a closed
    /// connection fails and stops the connection from reading the error
    /// that is already in the socket.
    pub fn expect_protocol_error(&mut self) -> anyhow::Result<ProtocolError> {
        let error = match self.dispatch_until(TIMEOUT, |_| false) {
            Ok(_) => bail!("the compositor posted no protocol error within {TIMEOUT:?}"),
            Err(error) => error,
        };
        match error.downcast::<WaylandError>() {
            Ok(WaylandError::Protocol(error)) => Ok(error),
            Ok(other) => Err(other.into()),
            Err(error) => match error.downcast::<DispatchError>() {
                Ok(DispatchError::Backend(WaylandError::Protocol(error))) => Ok(error),
                Ok(other) => Err(other.into()),
                Err(error) => Err(error),
            },
        }
    }

    /// Binds the seat and returns the capabilities it announces.
    pub fn seat_capabilities(&mut self) -> anyhow::Result<wl_seat::Capability> {
        let _seat: wl_seat::WlSeat = self.globals_list.bind(&self.queue.handle(), 1..=7, ())?;
        self.roundtrip()?;
        self.state
            .seat_capabilities
            .context("the seat announced no capabilities")
    }

    /// Binds the seat and its keyboard, to learn where keyboard focus goes.
    pub fn bind_keyboard(&mut self) -> anyhow::Result<()> {
        let qh = self.queue.handle();
        let seat: wl_seat::WlSeat = self.globals_list.bind(&qh, 1..=7, ())?;
        self.keyboard = Some(seat.get_keyboard(&qh, ()));
        self.roundtrip()
    }

    /// Binds the seat and its touch, which must have the capability.
    pub fn bind_touch(&mut self) -> anyhow::Result<()> {
        let qh = self.queue.handle();
        let seat: wl_seat::WlSeat = self.globals_list.bind(&qh, 1..=7, ())?;
        self.touch = Some(seat.get_touch(&qh, ()));
        self.roundtrip()
    }

    /// Binds the seat and its pointer, which must have the capability.
    pub fn bind_pointer(&mut self) -> anyhow::Result<()> {
        let qh = self.queue.handle();
        let seat: wl_seat::WlSeat = self.globals_list.bind(&qh, 1..=7, ())?;
        self.pointer = Some(seat.get_pointer(&qh, ()));
        self.roundtrip()
    }

    /// The `wl_pointer` events received since the last call, once the
    /// compositor has processed everything sent so far.
    pub fn take_pointer_events(&mut self) -> anyhow::Result<Vec<PointerEvent>> {
        self.roundtrip()?;
        Ok(std::mem::take(&mut self.state.pointer_events))
    }

    /// Has the pointer, which is on a window of the client, look like a
    /// `width` by `height` rectangle whose `hotspot` is where it points.
    pub fn show_cursor(
        &mut self,
        (width, height): (i32, i32),
        hotspot: (i32, i32),
        rgb: [u8; 3],
    ) -> anyhow::Result<wl_surface::WlSurface> {
        let surface = self.create_surface();
        self.pointer
            .as_ref()
            .context("no pointer is bound")?
            .set_cursor(
                self.state.pointer_enter,
                Some(&surface),
                hotspot.0,
                hotspot.1,
            );
        let buffer = self.buffer(width, height, Fill::Opaque(rgb))?;
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, width, height);
        surface.commit();
        self.roundtrip()?;
        Ok(surface)
    }

    /// Hides the pointer while it is on a window of the client.
    pub fn hide_cursor(&mut self) -> anyhow::Result<()> {
        self.pointer
            .as_ref()
            .context("no pointer is bound")?
            .set_cursor(self.state.pointer_enter, None, 0, 0);
        self.roundtrip()
    }

    /// Asks to be told, in `is_idle`, that no input came for `timeout_ms`.
    pub fn notify_idle(&mut self, timeout_ms: u32) -> anyhow::Result<()> {
        let qh = self.queue.handle();
        let seat: wl_seat::WlSeat = self.globals_list.bind(&qh, 1..=7, ())?;
        let notifier: ext_idle_notifier_v1::ExtIdleNotifierV1 =
            self.globals_list.bind(&qh, 2..=2, ())?;
        notifier.get_input_idle_notification(timeout_ms, &seat, &qh, ());
        self.roundtrip()
    }

    /// Keeps the console awake for `surface`, as an app does.
    pub fn inhibit_idle(
        &mut self,
        surface: &wl_surface::WlSurface,
    ) -> anyhow::Result<zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1> {
        let qh = self.queue.handle();
        let manager: zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1 =
            self.globals_list.bind(&qh, 1..=1, ())?;
        let inhibitor = manager.create_inhibitor(surface, &qh, ());
        self.roundtrip()?;
        Ok(inhibitor)
    }

    /// The `wl_touch` events received since the last call, once the
    /// compositor has processed everything sent so far.
    pub fn take_touch_events(&mut self) -> anyhow::Result<Vec<TouchEvent>> {
        self.roundtrip()?;
        Ok(std::mem::take(&mut self.state.touch_events))
    }

    /// Whether the keyboard focus is on `window`.
    pub fn has_keyboard_focus(&self, window: &Window) -> bool {
        keyboard_focus(&self.state.keyboard_events, &window.surface.id())
    }

    /// Waits until `window` has the keyboard focus (or has lost it).
    pub fn wait_keyboard_focus(
        &mut self,
        window: &Window,
        what: &str,
        focused: bool,
    ) -> anyhow::Result<()> {
        let id = window.surface.id();
        self.wait_for(what, |state| {
            keyboard_focus(&state.keyboard_events, &id) == focused
        })
    }

    /// Binds `hearth_shell_v1`, which only the shell sees.
    pub fn bind_shell(&mut self) -> anyhow::Result<&hearth_shell_v1::HearthShellV1> {
        let shell = self.globals_list.bind(&self.queue.handle(), 1..=1, ())?;
        Ok(self.shell.insert(shell))
    }

    pub fn shell(&self) -> anyhow::Result<&hearth_shell_v1::HearthShellV1> {
        self.shell.as_ref().context("hearth_shell_v1 is not bound")
    }

    /// Destroys the `hearth_shell_v1` object, keeping the connection.
    pub fn destroy_shell(&mut self) -> anyhow::Result<()> {
        self.shell
            .take()
            .context("hearth_shell_v1 is not bound")?
            .destroy();
        self.roundtrip()
    }

    /// Destroys the `hearth_shell_v1` object and binds a new one in the
    /// same request batch, so the compositor handles both at once.
    pub fn rebind_shell(&mut self) -> anyhow::Result<()> {
        self.shell
            .take()
            .context("hearth_shell_v1 is not bound")?
            .destroy();
        self.bind_shell()?;
        self.roundtrip()
    }

    /// Asks for the controllers to be numbered in the order of `ids`.
    pub fn set_player_order(&mut self, ids: &[u32]) -> anyhow::Result<()> {
        let bytes: Vec<u8> = ids.iter().flat_map(|id| id.to_ne_bytes()).collect();
        self.set_player_order_bytes(bytes)
    }

    /// Like [`Client::set_player_order`], with an array of any length.
    pub fn set_player_order_bytes(&mut self, bytes: Vec<u8>) -> anyhow::Result<()> {
        self.shell()?.set_player_order(bytes);
        self.connection.flush()?;
        Ok(())
    }

    pub fn set_confirm_button(&mut self, choice: ConfirmChoice) -> anyhow::Result<()> {
        self.shell()?.set_confirm_button(choice);
        self.connection.flush()?;
        Ok(())
    }

    /// Chooses what games see for each button of the controllers with
    /// `labels`, as `game_button` values.
    pub fn set_game_buttons(
        &mut self,
        labels: ButtonLabels,
        buttons: &[u32],
    ) -> anyhow::Result<()> {
        let bytes = buttons.iter().flat_map(|id| id.to_ne_bytes()).collect();
        self.shell()?.set_game_buttons(labels, bytes);
        self.connection.flush()?;
        Ok(())
    }

    /// Chooses whether games may make controllers vibrate.
    pub fn set_vibration(&mut self, enabled: bool) -> anyhow::Result<()> {
        self.shell()?.set_vibration(enabled.into());
        self.connection.flush()?;
        Ok(())
    }

    /// Turns the motors of every controller off.
    pub fn stop_vibration(&mut self) -> anyhow::Result<()> {
        self.shell()?.stop_vibration();
        self.connection.flush()?;
        Ok(())
    }

    /// The object of the controller `id`.
    fn controller(&self, id: u32) -> anyhow::Result<&hearth_controller_v1::HearthControllerV1> {
        self.state
            .controllers
            .iter()
            .find(|(controller, _)| *controller == id)
            .map(|(_, object)| object)
            .with_context(|| format!("no controller object for {id}"))
    }

    /// Asks for the raw input of the controller `id`, with the next
    /// roundtrip or wait; a stream asked for before is left alive.
    pub fn start_input(&mut self, id: u32) -> anyhow::Result<()> {
        let input = self.controller(id)?.start_input(&self.queue.handle(), ());
        self.input = Some(input);
        Ok(())
    }

    /// Destroys the raw input stream.
    pub fn destroy_input(&mut self) -> anyhow::Result<()> {
        self.input.take().context("no raw input stream")?.destroy();
        self.roundtrip()
    }

    /// Destroys the object of the controller `id`.
    pub fn destroy_controller(&mut self, id: u32) -> anyhow::Result<()> {
        self.controller(id)?.destroy();
        self.state
            .controllers
            .retain(|(controller, _)| *controller != id);
        self.roundtrip()
    }

    /// Asks for the output named `name` to fade to `level` in
    /// `duration_ms`.
    pub fn set_output_level(
        &mut self,
        name: &str,
        level: f64,
        duration_ms: u32,
    ) -> anyhow::Result<()> {
        let output = self.output_named(name)?;
        self.shell()?.set_output_level(&output, level, duration_ms);
        self.roundtrip()
    }

    pub fn take_output_policy(&mut self) -> anyhow::Result<()> {
        self.shell()?.take_output_policy();
        self.roundtrip()
    }

    /// Asks for the displays on the connectors `enabled`, and no other, to
    /// be enabled, with `primary` as the primary one.
    pub fn configure_outputs(
        &mut self,
        serial: u32,
        enabled: &[&str],
        primary: &str,
    ) -> anyhow::Result<()> {
        let enabled = enabled
            .iter()
            .map(|connector| self.display(connector).map(|d| d.id))
            .collect::<anyhow::Result<Vec<u32>>>()?;
        let primary = self.display(primary)?.id;
        self.configure_displays(serial, &enabled, primary)
    }

    /// Like [`Client::configure_outputs`], by display ids.
    pub fn configure_displays(
        &mut self,
        serial: u32,
        enabled: &[u32],
        primary: u32,
    ) -> anyhow::Result<()> {
        let enabled = enabled.iter().flat_map(|id| id.to_ne_bytes()).collect();
        self.shell()?.configure_outputs(serial, enabled, primary);
        self.roundtrip()
    }

    /// Enables every connected display, with the one on `connector` as the
    /// primary one.
    pub fn make_primary(&mut self, connector: &str) -> anyhow::Result<()> {
        self.take_output_policy()?;
        let enabled: Vec<u32> = self
            .state
            .displays
            .iter()
            .filter(|d| !d.removed)
            .map(|d| d.id)
            .collect();
        let primary = self.display(connector)?.id;
        self.configure_displays(1, &enabled, primary)
    }

    /// The connected display on `connector`.
    pub fn display(&self, connector: &str) -> anyhow::Result<&DisplayInfo> {
        self.state
            .displays
            .iter()
            .find(|d| d.connector == connector && !d.removed)
            .with_context(|| {
                format!(
                    "no display on {connector}; displays: {:?}",
                    self.state.displays
                )
            })
    }

    /// Binds `hearth_game_v1`, which only games see.
    pub fn bind_game(&mut self) -> anyhow::Result<&hearth_game_v1::HearthGameV1> {
        let game = self.globals_list.bind(&self.queue.handle(), 1..=1, ())?;
        Ok(self.game.insert(game))
    }

    fn game(&self) -> anyhow::Result<&hearth_game_v1::HearthGameV1> {
        self.game.as_ref().context("hearth_game_v1 is not bound")
    }

    /// Has the clients of the game that connect from now on see displays of at most `height`
    /// lines.
    pub fn set_display_height(&mut self, height: u32) -> anyhow::Result<()> {
        self.game()?.set_display_height(height);
        self.roundtrip()
    }

    /// How many pictures of the game were shown.
    pub fn count_frames(&mut self) -> anyhow::Result<u32> {
        self.game()?.count_frames();
        self.roundtrip()?;
        self.state.game_frames.pop().context("no answer")
    }

    /// Asks the compositor, as the shell, to let clients connect to a new
    /// socket as a game: with the given sandbox engine and instance id, or
    /// without them.
    pub fn create_game_socket(
        &mut self,
        sandbox_engine: Option<&str>,
        instance_id: Option<&str>,
    ) -> anyhow::Result<GameSocket> {
        let qh = self.queue.handle();
        let manager: wp_security_context_manager_v1::WpSecurityContextManagerV1 =
            self.globals_list.bind(&qh, 1..=1, ())?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("socket");
        let listener = UnixListener::bind(&path)?;
        let (close, close_peer) = UnixStream::pair()?;
        let context = manager.create_listener(listener.as_fd(), close_peer.as_fd(), &qh, ());
        if let Some(engine) = sandbox_engine {
            context.set_sandbox_engine(engine.to_owned());
        }
        if let Some(id) = instance_id {
            context.set_instance_id(id.to_owned());
        }
        context.commit();
        context.destroy();
        manager.destroy();
        self.roundtrip()?;
        Ok(GameSocket {
            path,
            _dir: dir,
            _close: close,
        })
    }

    /// Creates a toplevel that asks to be fullscreen, without committing it.
    pub fn create_window(&mut self) -> Window {
        let qh = self.queue.handle();
        let index = self.state.toplevels.len();
        self.state.toplevels.push(ToplevelInfo::default());
        let surface = self.globals.compositor.create_surface(&qh, ());
        let xdg_surface = self.globals.wm_base.get_xdg_surface(&surface, &qh, index);
        let toplevel = xdg_surface.get_toplevel(&qh, index);
        toplevel.set_fullscreen(None);
        Window {
            index,
            surface,
            toplevel,
            xdg_surface,
        }
    }

    /// Asks to draw the decoration of the toplevel itself.
    pub fn request_client_side_decoration(
        &mut self,
        window: &Window,
    ) -> anyhow::Result<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1> {
        self.state.toplevels[window.index].decoration = None;
        let qh = self.queue.handle();
        let manager: zxdg_decoration_manager_v1::ZxdgDecorationManagerV1 =
            self.globals_list.bind(&qh, 2..=2, ())?;
        let decoration = manager.get_toplevel_decoration(&window.toplevel, &qh, window.index);
        decoration.set_mode(zxdg_toplevel_decoration_v1::Mode::ClientSide);
        manager.destroy();
        Ok(decoration)
    }

    /// Shows the content of `window` at `width` by `height`, whatever the
    /// size of its buffer.
    pub fn set_viewport(&mut self, window: &Window, width: i32, height: i32) -> anyhow::Result<()> {
        let qh = self.queue.handle();
        let viewporter: wp_viewporter::WpViewporter = self.globals_list.bind(&qh, 1..=1, ())?;
        let viewport = viewporter.get_viewport(&window.surface, &qh, ());
        viewport.set_destination(width, height);
        window.surface.commit();
        self.roundtrip()
    }

    /// Assigns the toplevel to a `hearth_game_v1` screen. Sent before the
    /// first commit.
    pub fn set_screen(&self, window: &Window, screen: u32) -> anyhow::Result<()> {
        self.game()?.set_screen(&window.toplevel, screen);
        Ok(())
    }

    /// Creates a toplevel, sets what `spec` asks for before the first
    /// commit, and maps it.
    pub fn show(&mut self, spec: WindowSpec) -> anyhow::Result<Window> {
        let window = self.create_window();
        if let Some(role) = spec.role {
            self.shell()?.set_role(&window.surface, role);
        }
        if spec.dim > 0.0 {
            self.shell()?.set_overlay_dim(&window.surface, spec.dim);
        }
        if let Some(screen) = spec.screen {
            self.set_screen(&window, screen)?;
        }
        if let Some(name) = spec.output {
            let output = self.output_named(name)?.clone();
            window.toplevel.set_fullscreen(Some(&output));
        }
        self.show_window(&window, spec)?;
        Ok(window)
    }

    /// Creates and maps a window of its own size that belongs to `owner`.
    pub fn show_dialog(&mut self, owner: &Window, spec: WindowSpec) -> anyhow::Result<Window> {
        let window = self.create_window();
        window.toplevel.set_parent(Some(&owner.toplevel));
        self.show_window(&window, spec)?;
        Ok(window)
    }

    fn show_window(&mut self, window: &Window, spec: WindowSpec) -> anyhow::Result<()> {
        let Some((width, height)) = spec.windowed else {
            return self.map(window, spec.fill);
        };
        window.toplevel.unset_fullscreen();
        self.configure(window)?;
        self.draw_sized(window, (width, height), spec.fill)
    }

    /// Commits the toplevel, waits for its initial configure and attaches a
    /// buffer of the configured size.
    pub fn map(&mut self, window: &Window, fill: Fill) -> anyhow::Result<()> {
        self.configure(window)?;
        self.draw(window, fill)
    }

    fn configure(&mut self, window: &Window) -> anyhow::Result<()> {
        window.surface.commit();
        self.wait_for("the initial configure", |state| {
            state.toplevels[window.index].configured
        })
    }

    /// Attaches a new buffer of the size the compositor last configured, for
    /// a toplevel that was resized.
    pub fn draw(&mut self, window: &Window, fill: Fill) -> anyhow::Result<()> {
        let (width, height) = self.state.toplevels[window.index].size;
        ensure!(
            width > 0 && height > 0,
            "configured with size {width}x{height}"
        );
        self.draw_sized(window, (width, height), fill)
    }

    fn draw_sized(
        &mut self,
        window: &Window,
        (width, height): (i32, i32),
        fill: Fill,
    ) -> anyhow::Result<()> {
        let buffer = self.buffer(width, height, fill)?;
        window.surface.attach(Some(&buffer), 0, 0);
        window.surface.damage_buffer(0, 0, width, height);
        window.surface.commit();
        self.roundtrip()
    }

    /// A buffer of `width` by `height` pixels showing `fill`.
    fn buffer(&self, width: i32, height: i32, fill: Fill) -> anyhow::Result<wl_buffer::WlBuffer> {
        let qh = self.queue.handle();
        let (format, pixel) = match fill {
            Fill::Opaque([r, g, b]) => (wl_shm::Format::Xrgb8888, [b, g, r, 0xff]),
            Fill::OpaqueWithAlpha([r, g, b]) => (wl_shm::Format::Argb8888, [b, g, r, 0xff]),
            Fill::Transparent => (wl_shm::Format::Argb8888, [0; 4]),
        };
        let stride = width * 4;
        let pixels: Vec<u8> = pixel
            .iter()
            .copied()
            .cycle()
            .take((stride * height) as usize)
            .collect();
        let mut file = File::from(memfd_create("hearth-level2", MemfdFlags::CLOEXEC)?);
        file.write_all(&pixels)?;
        let pool = self
            .globals
            .shm
            .create_pool(file.as_fd(), stride * height, &qh, ());
        let buffer = pool.create_buffer(0, width, height, stride, format, &qh, ());
        pool.destroy();
        Ok(buffer)
    }

    /// Creates a surface without a role.
    pub fn create_surface(&self) -> wl_surface::WlSurface {
        self.globals
            .compositor
            .create_surface(&self.queue.handle(), ())
    }

    /// Shows an opaque popup of `rgb` over `parent`, at `rect` (x, y, width,
    /// height) relative to it.
    pub fn show_popup(
        &mut self,
        parent: &Window,
        rect: (i32, i32, i32, i32),
        rgb: [u8; 3],
    ) -> anyhow::Result<Popup> {
        self.show_popup_on(&parent.xdg_surface, rect, rgb)
    }

    /// Shows a popup over another one, as `show_popup` does.
    pub fn show_nested_popup(
        &mut self,
        parent: &Popup,
        rect: (i32, i32, i32, i32),
        rgb: [u8; 3],
    ) -> anyhow::Result<Popup> {
        self.show_popup_on(&parent.xdg_surface, rect, rgb)
    }

    fn show_popup_on(
        &mut self,
        parent: &xdg_surface::XdgSurface,
        rect: (i32, i32, i32, i32),
        rgb: [u8; 3],
    ) -> anyhow::Result<Popup> {
        let popup = self.create_popup(Some(parent), rect);
        popup.surface.commit();
        self.wait_for("the configure of the popup", |state| {
            state.popups[popup.index.0].configured
        })?;
        let (_, _, width, height) = rect;
        let buffer = self.buffer(width, height, Fill::Opaque(rgb))?;
        popup.surface.attach(Some(&buffer), 0, 0);
        popup.surface.damage_buffer(0, 0, width, height);
        popup.surface.commit();
        self.roundtrip()?;
        Ok(popup)
    }

    /// Creates a popup that names itself as its parent.
    pub fn create_popup_of_itself(&mut self) -> Popup {
        self.create_popup(None, (0, 0, 10, 10))
    }

    /// Gives the popup a window geometry (x, y, width, height) inside its
    /// surface.
    pub fn set_popup_geometry(
        &mut self,
        popup: &Popup,
        (x, y, width, height): (i32, i32, i32, i32),
    ) -> anyhow::Result<()> {
        popup.xdg_surface.set_window_geometry(x, y, width, height);
        popup.surface.commit();
        self.roundtrip()
    }

    /// Creates a popup of `parent`, or of itself without one.
    fn create_popup(
        &mut self,
        parent: Option<&xdg_surface::XdgSurface>,
        rect: (i32, i32, i32, i32),
    ) -> Popup {
        let qh = self.queue.handle();
        let index = PopupIndex(self.state.popups.len());
        self.state.popups.push(PopupInfo::default());
        let surface = self.create_surface();
        let xdg_surface = self.globals.wm_base.get_xdg_surface(&surface, &qh, index);
        let positioner = self.positioner(rect);
        let parent = parent.unwrap_or(&xdg_surface);
        let popup = xdg_surface.get_popup(Some(parent), &positioner, &qh, index);
        positioner.destroy();
        Popup {
            surface,
            xdg_surface,
            popup,
            index,
        }
    }

    /// Asks for the popup to be at `rect`, of the same size.
    pub fn move_popup(&mut self, popup: &Popup, rect: (i32, i32, i32, i32)) -> anyhow::Result<()> {
        let positioner = self.positioner(rect);
        popup.popup.reposition(&positioner, 0);
        positioner.destroy();
        self.wait_for("the popup to be told its place", |state| {
            state.popups[popup.index.0].rect == rect
        })?;
        popup.surface.commit();
        self.roundtrip()
    }

    pub fn close_popup(&mut self, popup: Popup) -> anyhow::Result<()> {
        popup.popup.destroy();
        popup.xdg_surface.destroy();
        self.roundtrip()
    }

    pub fn popup(&self, popup: &Popup) -> &PopupInfo {
        &self.state.popups[popup.index.0]
    }

    fn positioner(
        &self,
        (x, y, width, height): (i32, i32, i32, i32),
    ) -> xdg_positioner::XdgPositioner {
        let positioner = self
            .globals
            .wm_base
            .create_positioner(&self.queue.handle(), ());
        positioner.set_size(width, height);
        positioner.set_anchor_rect(0, 0, 1, 1);
        positioner.set_anchor(xdg_positioner::Anchor::TopLeft);
        positioner.set_gravity(xdg_positioner::Gravity::BottomRight);
        positioner.set_offset(x, y);
        positioner
    }

    /// Adds an opaque subsurface of `rgb` to `parent`, at `rect` (x, y,
    /// width, height) relative to it, and commits the parent to apply it.
    pub fn add_subsurface(
        &mut self,
        parent: &Window,
        rect: (i32, i32, i32, i32),
        rgb: [u8; 3],
    ) -> anyhow::Result<Subsurface> {
        let surface = self.create_surface();
        self.attach_subsurface(surface, parent, rect, rgb)
    }

    /// Makes `surface`, created earlier, an opaque subsurface of `rgb` of
    /// `parent`, as `add_subsurface` does.
    pub fn attach_subsurface(
        &mut self,
        surface: wl_surface::WlSurface,
        parent: &Window,
        rect: (i32, i32, i32, i32),
        rgb: [u8; 3],
    ) -> anyhow::Result<Subsurface> {
        let qh = self.queue.handle();
        let (x, y, width, height) = rect;
        let subsurface =
            self.globals
                .subcompositor
                .get_subsurface(&surface, &parent.surface, &qh, ());
        subsurface.set_position(x, y);
        let buffer = self.buffer(width, height, Fill::Opaque(rgb))?;
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, width, height);
        surface.commit();
        parent.surface.commit();
        self.roundtrip()?;
        Ok(Subsurface {
            surface,
            subsurface,
        })
    }

    /// Creates a child of `parent` that commits on its own, and commits it.
    pub fn create_desynchronized_child(&mut self, parent: &Window) -> anyhow::Result<Subsurface> {
        let surface = self.create_surface();
        let qh = self.queue.handle();
        let subsurface =
            self.globals
                .subcompositor
                .get_subsurface(&surface, &parent.surface, &qh, ());
        subsurface.set_desync();
        surface.commit();
        self.roundtrip()?;
        Ok(Subsurface {
            surface,
            subsurface,
        })
    }

    /// Makes a child of another toplevel a child of `parent`, whose old
    /// parent is not committed.
    pub fn move_subsurface(
        &mut self,
        child: Subsurface,
        parent: &Window,
        rect: (i32, i32, i32, i32),
        rgb: [u8; 3],
    ) -> anyhow::Result<Subsurface> {
        child.subsurface.destroy();
        self.attach_subsurface(child.surface, parent, rect, rgb)
    }

    /// Destroys the subsurface role of a child of `parent`, whose surface
    /// lives on, and commits the parent.
    pub fn detach_subsurface(
        &mut self,
        child: Subsurface,
        parent: &Window,
    ) -> anyhow::Result<wl_surface::WlSurface> {
        child.subsurface.destroy();
        parent.surface.commit();
        self.roundtrip()?;
        Ok(child.surface)
    }

    /// Asks for a frame callback of `window` and commits it.
    pub fn request_frame(&mut self, window: &Window) -> anyhow::Result<()> {
        window
            .surface
            .frame(&self.queue.handle(), FrameRequest(window.index));
        window.surface.commit();
        self.connection.flush()?;
        Ok(())
    }

    /// Destroys the toplevel and its surface.
    pub fn destroy_window(&mut self, window: Window) -> anyhow::Result<()> {
        window.toplevel.destroy();
        window.xdg_surface.destroy();
        window.surface.destroy();
        self.roundtrip()
    }

    /// Destroys the `xdg_toplevel`, leaving its surface and `xdg_surface`.
    pub fn destroy_toplevel(&mut self, window: &Window) -> anyhow::Result<()> {
        window.toplevel.destroy();
        self.roundtrip()
    }

    /// Sets the window geometry of `window`, which takes effect with a
    /// commit.
    pub fn set_window_geometry(
        &mut self,
        window: &Window,
        (x, y, width, height): (i32, i32, i32, i32),
    ) -> anyhow::Result<()> {
        window.xdg_surface.set_window_geometry(x, y, width, height);
        window.surface.commit();
        self.roundtrip()
    }

    /// Attaches no buffer to the toplevel any more.
    pub fn unmap(&mut self, window: &Window) -> anyhow::Result<()> {
        window.surface.attach(None, 0, 0);
        window.surface.commit();
        self.roundtrip()
    }

    /// What the compositor has told the client about `window`.
    pub fn toplevel(&self, window: &Window) -> &ToplevelInfo {
        &self.state.toplevels[window.index]
    }

    /// Waits until `window` satisfies `condition`.
    pub fn wait_toplevel(
        &mut self,
        window: &Window,
        what: &str,
        condition: impl Fn(&ToplevelInfo) -> bool,
    ) -> anyhow::Result<()> {
        self.wait_for(what, |state| condition(&state.toplevels[window.index]))
    }

    /// Waits until `window` has completed `count` frame callbacks.
    pub fn wait_frames(&mut self, window: &Window, count: u32) -> anyhow::Result<()> {
        self.wait_toplevel(window, "a frame callback", |t| t.frames >= count)
    }

    /// Dispatches events for `within`, and tells whether `window` completed
    /// `count` frame callbacks in that time.
    pub fn frames_within(
        &mut self,
        window: &Window,
        count: u32,
        within: Duration,
    ) -> anyhow::Result<bool> {
        self.dispatch_until(within, |state| {
            state.toplevels[window.index].frames >= count
        })
    }

    /// Waits until the shell has received an event satisfying `condition`.
    pub fn wait_shell_event(
        &mut self,
        what: &str,
        condition: impl Fn(&ShellEvent) -> bool,
    ) -> anyhow::Result<()> {
        self.wait_for(what, |state| state.shell_events.iter().any(&condition))
    }

    /// Waits until an event satisfying `condition` follows one satisfying
    /// `after`.
    pub fn wait_shell_event_after(
        &mut self,
        what: &str,
        after: impl Fn(&ShellEvent) -> bool,
        condition: impl Fn(&ShellEvent) -> bool,
    ) -> anyhow::Result<()> {
        self.wait_for(what, |state| {
            state
                .shell_events
                .iter()
                .position(&after)
                .is_some_and(|i| state.shell_events[i + 1..].iter().any(&condition))
        })
    }

    /// Dispatches events until `done` holds on the client's state, or
    /// `TIMEOUT` passes.
    pub fn wait_for(
        &mut self,
        what: &str,
        done: impl Fn(&ClientState) -> bool,
    ) -> anyhow::Result<()> {
        ensure!(
            self.dispatch_until(TIMEOUT, done)?,
            "{what} did not happen within {TIMEOUT:?}"
        );
        Ok(())
    }

    /// Like [`Client::wait_for`], running `retry` before each wait of
    /// `interval`: for a source that keeps sending, such as a controller,
    /// and may not be listened to yet.
    pub fn wait_for_retrying(
        &mut self,
        what: &str,
        interval: Duration,
        mut retry: impl FnMut() -> anyhow::Result<()>,
        done: impl Fn(&ClientState) -> bool,
    ) -> anyhow::Result<()> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            retry()?;
            if self.dispatch_until(interval, &done)? {
                return Ok(());
            }
            ensure!(
                Instant::now() < deadline,
                "{what} did not happen within {TIMEOUT:?}"
            );
        }
    }

    /// Dispatches events until `done` holds on the client's state, which
    /// returns true, or `timeout` passes, which returns false.
    fn dispatch_until(
        &mut self,
        timeout: Duration,
        done: impl Fn(&ClientState) -> bool,
    ) -> anyhow::Result<bool> {
        let deadline = Instant::now() + timeout;
        loop {
            self.queue.dispatch_pending(&mut self.state)?;
            if done(&self.state) {
                return Ok(true);
            }
            self.connection.flush()?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(false);
            }
            if let Some(guard) = self.queue.prepare_read() {
                let fd = guard.connection_fd();
                let mut fds = [PollFd::new(&fd, PollFlags::IN | PollFlags::ERR)];
                if poll(&mut fds, Some(&timespec(remaining)?))? > 0 {
                    read_events(guard)?;
                }
            }
        }
    }

    /// Dispatches the events that have already reached the client's socket,
    /// without asking the compositor for anything or waiting for it.
    pub fn dispatch_arrived(&mut self) -> anyhow::Result<()> {
        if let Some(guard) = self.queue.prepare_read() {
            read_events(guard)?;
        }
        self.queue.dispatch_pending(&mut self.state)?;
        Ok(())
    }

    /// The `wl_output` bound last for the output named `name`, after
    /// binding the outputs advertised since the last call.
    pub fn output_named(&mut self, name: &str) -> anyhow::Result<wl_output::WlOutput> {
        let infos = self.bind_outputs()?;
        let index = infos
            .iter()
            .rposition(|info| info.name == name)
            .with_context(|| format!("no output named {name}; outputs: {infos:?}"))?;
        Ok(self.outputs[index].1.clone())
    }
}

impl ClientState {
    /// Forgets the displays of a shell object that is destroyed.
    pub fn forget_displays(&mut self) {
        self.displays.clear();
        self.display_objects.clear();
    }

    fn connector(&self, id: u32) -> Option<String> {
        self.displays
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.connector.clone())
    }

    /// The enter and leave events of `surface`, in arrival order.
    pub fn output_events(&self, surface: &wl_surface::WlSurface) -> Vec<SurfaceOutputEvent> {
        let id = surface.id();
        self.surface_output_events
            .iter()
            .filter(|(surface, ..)| *surface == id)
            .map(|&(_, enter, output)| {
                let name = self.outputs[output].name.clone();
                if enter {
                    SurfaceOutputEvent::Enter(name)
                } else {
                    SurfaceOutputEvent::Leave(name)
                }
            })
            .collect()
    }

    /// The names of the outputs `surface` has entered and not left.
    pub fn surface_outputs(&self, surface: &wl_surface::WlSurface) -> Vec<String> {
        let mut outputs: Vec<String> = Vec::new();
        for event in self.output_events(surface) {
            match event {
                SurfaceOutputEvent::Enter(name) => outputs.push(name),
                SurfaceOutputEvent::Leave(name) => outputs.retain(|n| *n != name),
            }
        }
        outputs
    }
}

/// Whether the last focus event of `surface` is an enter.
fn keyboard_focus(events: &[KeyboardEvent], surface: &ObjectId) -> bool {
    events
        .iter()
        .rev()
        .find_map(|event| match event {
            KeyboardEvent::Enter(id) if id == surface => Some(true),
            KeyboardEvent::Leave(id) if id == surface => Some(false),
            _ => None,
        })
        .unwrap_or(false)
}

/// Reads what is in the socket, which may be nothing.
fn read_events(guard: ReadEventsGuard) -> anyhow::Result<()> {
    match guard.read() {
        Ok(_) => Ok(()),
        Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn timespec(duration: Duration) -> anyhow::Result<Timespec> {
    Ok(Timespec {
        tv_sec: duration.as_secs().try_into()?,
        tv_nsec: duration.subsec_nanos().into(),
    })
}

/// `GlobalListContents` tracks the globals itself; the client also records
/// the order in which they come and go.
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ClientState {
    fn event(
        state: &mut Self,
        _: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        state.global_events.push(match event {
            wl_registry::Event::Global { interface, .. } => GlobalEvent::Added(interface),
            wl_registry::Event::GlobalRemove { .. } => GlobalEvent::Removed,
            _ => return,
        });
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

impl Dispatch<hearth_game_v1::HearthGameV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        _: &hearth_game_v1::HearthGameV1,
        event: hearth_game_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            hearth_game_v1::Event::Frames { count } => state.game_frames.push(count),
            hearth_game_v1::Event::DisplaySize { width, height } => {
                state.display_size = Some((width, height));
            }
        }
    }
}

impl Dispatch<wl_surface::WlSurface, ()> for ClientState {
    fn event(
        state: &mut Self,
        surface: &wl_surface::WlSurface,
        event: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let (output, enter) = match event {
            wl_surface::Event::Enter { output } => (output, true),
            wl_surface::Event::Leave { output } => (output, false),
            _ => return,
        };
        let Some(&output) = output.data::<usize>() else {
            unreachable!("every wl_output is bound with its index");
        };
        state
            .surface_output_events
            .push((surface.id(), enter, output));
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

impl Dispatch<wl_callback::WlCallback, u64> for ClientState {
    fn event(
        state: &mut Self,
        _: &wl_callback::WlCallback,
        event: wl_callback::Event,
        serial: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            state.synced = state.synced.max(*serial);
        }
    }
}

/// Identifies the toplevel a frame callback was requested for.
struct FrameRequest(usize);

impl Dispatch<wl_callback::WlCallback, FrameRequest> for ClientState {
    fn event(
        state: &mut Self,
        _: &wl_callback::WlCallback,
        event: wl_callback::Event,
        request: &FrameRequest,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event
            && let Some(toplevel) = state.toplevels.get_mut(request.0)
        {
            toplevel.frames += 1;
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for ClientState {
    fn event(
        state: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Enter { surface, .. } => state
                .keyboard_events
                .push(KeyboardEvent::Enter(surface.id())),
            wl_keyboard::Event::Leave { surface, .. } => state
                .keyboard_events
                .push(KeyboardEvent::Leave(surface.id())),
            wl_keyboard::Event::Key { key, .. } => {
                state.keyboard_events.push(KeyboardEvent::Key(key));
            }
            _ => {}
        }
    }
}

impl Dispatch<ext_idle_notification_v1::ExtIdleNotificationV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        _: &ext_idle_notification_v1::ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_idle_notification_v1::Event::Idled => state.is_idle = true,
            ext_idle_notification_v1::Event::Resumed => state.is_idle = false,
            _ => {}
        }
    }
}

impl Dispatch<wl_touch::WlTouch, ()> for ClientState {
    fn event(
        state: &mut Self,
        _: &wl_touch::WlTouch,
        event: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        state.touch_events.push(match event {
            wl_touch::Event::Down {
                surface, id, x, y, ..
            } => TouchEvent::Down {
                surface: surface.id(),
                id,
                x,
                y,
            },
            wl_touch::Event::Motion { id, x, y, .. } => TouchEvent::Motion { id, x, y },
            wl_touch::Event::Up { id, .. } => TouchEvent::Up { id },
            wl_touch::Event::Frame => TouchEvent::Frame,
            wl_touch::Event::Cancel => TouchEvent::Cancel,
            _ => return,
        });
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for ClientState {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let event = match event {
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x: x,
                surface_y: y,
            } => {
                state.pointer_enter = serial;
                let surface = surface.id();
                PointerEvent::Enter { surface, x, y }
            }
            wl_pointer::Event::Leave { surface, .. } => PointerEvent::Leave(surface.id()),
            wl_pointer::Event::Motion {
                surface_x: x,
                surface_y: y,
                ..
            } => PointerEvent::Motion { x, y },
            wl_pointer::Event::Button { button, state, .. } => PointerEvent::Button {
                code: button,
                pressed: state == WEnum::Value(wl_pointer::ButtonState::Pressed),
            },
            wl_pointer::Event::Frame => PointerEvent::Frame,
            _ => return,
        };
        state.pointer_events.push(event);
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

/// Acknowledges every configure at once: the scenarios do not resize.
impl Dispatch<xdg_surface::XdgSurface, usize> for ClientState {
    fn event(
        state: &mut Self,
        xdg_surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg_surface.ack_configure(serial);
            if let Some(toplevel) = state.toplevels.get_mut(*index) {
                toplevel.configured = true;
                toplevel.configures += 1;
            }
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, PopupIndex> for ClientState {
    fn event(
        state: &mut Self,
        xdg_surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        &PopupIndex(index): &PopupIndex,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg_surface.ack_configure(serial);
            state.popups[index].configured = true;
        }
    }
}

impl Dispatch<xdg_popup::XdgPopup, PopupIndex> for ClientState {
    fn event(
        state: &mut Self,
        _: &xdg_popup::XdgPopup,
        event: xdg_popup::Event,
        &PopupIndex(index): &PopupIndex,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_popup::Event::Configure {
                x,
                y,
                width,
                height,
            } => state.popups[index].rect = (x, y, width, height),
            xdg_popup::Event::PopupDone => state.popups[index].dismissed = true,
            _ => {}
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, usize> for ClientState {
    fn event(
        state: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(info) = state.toplevels.get_mut(*index) else {
            return;
        };
        if let xdg_toplevel::Event::Configure {
            width,
            height,
            states,
        } = event
        {
            info.size = (width, height);
            info.states = states
                .chunks_exact(4)
                .filter_map(|c| {
                    let value = u32::from_ne_bytes([c[0], c[1], c[2], c[3]]);
                    xdg_toplevel::State::try_from(value).ok()
                })
                .collect();
        }
    }
}

impl Dispatch<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1, usize> for ClientState {
    fn event(
        state: &mut Self,
        _: &zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1,
        event: zxdg_toplevel_decoration_v1::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zxdg_toplevel_decoration_v1::Event::Configure { mode } = event
            && let Some(info) = state.toplevels.get_mut(*index)
        {
            info.decoration = mode.into_result().ok();
        }
    }
}

impl Dispatch<hearth_shell_v1::HearthShellV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        _: &hearth_shell_v1::HearthShellV1,
        event: hearth_shell_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let event = match event {
            hearth_shell_v1::Event::AppPlays { plays } => {
                state.app_plays = plays != 0;
                return;
            }
            hearth_shell_v1::Event::Display { display, id } => {
                state.display_objects.push(display);
                state.displays.push(DisplayInfo {
                    id,
                    connector: String::new(),
                    built_in: false,
                    identity: None,
                    removed: false,
                });
                return;
            }
            hearth_shell_v1::Event::OutputConfiguration {
                serial,
                enabled,
                primary,
            } => ShellEvent::OutputConfiguration {
                serial,
                enabled: enabled
                    .chunks_exact(4)
                    .filter_map(|c| state.connector(u32::from_ne_bytes([c[0], c[1], c[2], c[3]])))
                    .collect(),
                primary: state.connector(primary),
            },
            hearth_shell_v1::Event::PrimaryOutput { output } => {
                let name = output
                    .data::<usize>()
                    .and_then(|index| state.outputs.get(*index))
                    .map(|info| info.name.clone())
                    .unwrap_or_default();
                ShellEvent::PrimaryOutput(name)
            }
            hearth_shell_v1::Event::OutputLevel { output, level } => ShellEvent::OutputLevel {
                output: output
                    .data::<usize>()
                    .and_then(|index| state.outputs.get(*index))
                    .map(|info| info.name.clone())
                    .unwrap_or_default(),
                level,
            },
            hearth_shell_v1::Event::RetainedFrame { output } => ShellEvent::RetainedFrame(
                output
                    .data::<usize>()
                    .and_then(|index| state.outputs.get(*index))
                    .map(|info| info.name.clone())
                    .unwrap_or_default(),
            ),
            hearth_shell_v1::Event::ButtonLabels {
                labels: WEnum::Value(labels),
            } => ShellEvent::ButtonLabels(labels),
            hearth_shell_v1::Event::ConfirmButton {
                place: WEnum::Value(place),
            } => ShellEvent::ConfirmButton(place),
            hearth_shell_v1::Event::Foreground { instance_id } => {
                ShellEvent::Foreground(instance_id)
            }
            hearth_shell_v1::Event::GameMapped { instance_id } => {
                ShellEvent::GameMapped(instance_id)
            }
            hearth_shell_v1::Event::GameGone { instance_id } => ShellEvent::GameGone(instance_id),
            hearth_shell_v1::Event::Action {
                action: WEnum::Value(action),
                state: WEnum::Value(pressed),
                controller,
                ..
            } => {
                let mut controllers = state.controllers.iter();
                let source = controllers.find(|(_, it)| Some(it) == controller.as_ref());
                state.action_sources.push(source.map(|(id, _)| *id));
                ShellEvent::Action {
                    action,
                    pressed: pressed == hearth_shell_v1::State::Pressed,
                }
            }
            hearth_shell_v1::Event::SystemKey {
                key: WEnum::Value(key),
                state: WEnum::Value(pressed),
                ..
            } => ShellEvent::SystemKey {
                key,
                pressed: pressed == hearth_shell_v1::State::Pressed,
            },
            hearth_shell_v1::Event::Controller { controller, id } => {
                state.controllers.push((id, controller));
                ShellEvent::Controller {
                    id,
                    event: ControllerEvent::Created,
                }
            }
            hearth_shell_v1::Event::ControllersInterrupted => ShellEvent::ControllersInterrupted,
            hearth_shell_v1::Event::ControllersDone => ShellEvent::ControllersDone,
            hearth_shell_v1::Event::Keyboard { id, syspath } => {
                ShellEvent::Keyboard { id, syspath }
            }
            hearth_shell_v1::Event::KeyboardRemoved { id } => ShellEvent::KeyboardRemoved { id },
            hearth_shell_v1::Event::PrimaryTouch { present } => ShellEvent::PrimaryTouch {
                present: present != 0,
            },
            _ => return,
        };
        state.shell_events.push(event);
    }

    wayland_client::event_created_child!(ClientState, hearth_shell_v1::HearthShellV1, [
        hearth_shell_v1::EVT_CONTROLLER_OPCODE => (hearth_controller_v1::HearthControllerV1, ()),
        hearth_shell_v1::EVT_DISPLAY_OPCODE => (hearth_display_v1::HearthDisplayV1, ()),
    ]);
}

impl Dispatch<hearth_display_v1::HearthDisplayV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        display: &hearth_display_v1::HearthDisplayV1,
        event: hearth_display_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(index) = state.display_objects.iter().position(|o| o == display) else {
            unreachable!("every display object is recorded when it is created");
        };
        let info = &mut state.displays[index];
        match event {
            hearth_display_v1::Event::Connector { name, built_in } => {
                info.connector = name;
                info.built_in = built_in == 1;
            }
            hearth_display_v1::Event::Identity {
                make,
                model,
                serial,
            } => info.identity = Some([make, model, serial]),
            hearth_display_v1::Event::Removed => {
                info.removed = true;
                display.destroy();
            }
        }
    }
}

impl Dispatch<hearth_controller_v1::HearthControllerV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        controller: &hearth_controller_v1::HearthControllerV1,
        event: hearth_controller_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(id) = state
            .controllers
            .iter()
            .find(|(_, object)| object == controller)
            .map(|(id, _)| *id)
        else {
            return;
        };
        let event = match event {
            hearth_controller_v1::Event::Name { name } => ControllerEvent::Name(name),
            hearth_controller_v1::Event::Connection {
                connection: WEnum::Value(connection),
            } => ControllerEvent::Connection(connection),
            hearth_controller_v1::Event::Device { syspath } => ControllerEvent::Device(syspath),
            hearth_controller_v1::Event::ButtonLabels {
                labels: WEnum::Value(labels),
            } => ControllerEvent::ButtonLabels(labels),
            hearth_controller_v1::Event::Player { number } => ControllerEvent::Player(number),
            hearth_controller_v1::Event::Active => ControllerEvent::Active,
            hearth_controller_v1::Event::Removed => ControllerEvent::Removed,
            _ => return,
        };
        state
            .shell_events
            .push(ShellEvent::Controller { id, event });
    }
}

impl Dispatch<hearth_controller_input_v1::HearthControllerInputV1, ()> for ClientState {
    fn event(
        state: &mut Self,
        _: &hearth_controller_input_v1::HearthControllerInputV1,
        event: hearth_controller_input_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let event = match event {
            hearth_controller_input_v1::Event::ConfirmButton {
                place: WEnum::Value(place),
            } => InputEvent::ConfirmButton(place),
            hearth_controller_input_v1::Event::Button {
                button: WEnum::Value(button),
                state: WEnum::Value(pressed),
                ..
            } => InputEvent::Button {
                button,
                pressed: pressed == hearth_shell_v1::State::Pressed,
            },
            hearth_controller_input_v1::Event::Axis {
                axis: WEnum::Value(axis),
                value,
                ..
            } => InputEvent::Axis { axis, value },
            hearth_controller_input_v1::Event::Ended => InputEvent::Ended,
            _ => return,
        };
        state.input_events.push(event);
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
    ext_idle_notifier_v1::ExtIdleNotifierV1,
    zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1,
    zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1,
    wl_compositor::WlCompositor,
    wl_subcompositor::WlSubcompositor,
    wl_subsurface::WlSubsurface,
    wl_shm::WlShm,
    wl_shm_pool::WlShmPool,
    wl_buffer::WlBuffer,
    wp_security_context_manager_v1::WpSecurityContextManagerV1,
    zxdg_decoration_manager_v1::ZxdgDecorationManagerV1,
    wp_viewporter::WpViewporter,
    wp_viewport::WpViewport,
    xdg_positioner::XdgPositioner,
    wp_security_context_v1::WpSecurityContextV1,
);
