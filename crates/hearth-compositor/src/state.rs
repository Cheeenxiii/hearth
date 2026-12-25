//! Compositor state shared by both backends: outputs, clients, the seat and
//! frame scheduling.

use std::collections::HashMap;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use smithay::desktop::utils::send_frames_surface_tree;
use smithay::input::{Seat, SeatState};
use smithay::output::Output;
use smithay::reexports::calloop::channel::{self, Sender};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{LoopHandle, LoopSignal, RegistrationToken};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, DisconnectReason, GlobalId,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Display, DisplayHandle};
use smithay::utils::{Clock, Logical, Monotonic, Point, SERIAL_COUNTER, Size};
use smithay::wayland::compositor::{CompositorClientState, CompositorState};
use smithay::wayland::dmabuf::DmabufState;
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::security_context::SecurityContextState;
use smithay::wayland::shell::xdg::XdgShellState;
use smithay::wayland::shm::ShmState;
use smithay::wayland::socket::ListeningSocketSource;
use smithay::wayland::viewporter::ViewporterState;

use crate::accept::Resilient;
use crate::backend::{Backend, RenderOutcome};
use crate::capture::Captures;
use crate::controller_protocol::InputStream;
use crate::decoration_protocol;
use crate::displays::{DisplayId, Displays};
use crate::input::controllers::{ControllerId, Registry};
use crate::input::inputplumber::{Event, InputPlumber};
use crate::input::keyboards::Keyboards;
use crate::input::touch::Touch;
use crate::input::{ButtonLabels, ConfirmChoice, ControllerFocus, UiAction};
use crate::layout::Layer;
use crate::output_level::{OutputLevel, RESTORE_FADE};
use crate::protocols::hearth_shell::hearth_controller_v1::HearthControllerV1;
use crate::protocols::hearth_shell::hearth_display_v1::HearthDisplayV1;
use crate::protocols::hearth_shell::hearth_shell_v1::HearthShellV1;
use crate::retained::{RetainedFrame, ToplevelId};
use crate::scene::CompositorImage;
use crate::service::Service;
use crate::stage::Stage;
use crate::windows::{ClientKind, Game, Toplevel};
use crate::{capture_protocol, display_source, game_protocol, shell_protocol};

/// Name of the Wayland socket in `$XDG_RUNTIME_DIR`. It is part of the
/// session's contract: client units set `WAYLAND_DISPLAY` to it.
pub const SOCKET_NAME: &str = "wayland-hearth";

/// Name of the Wayland socket of the programs that capture the picture of
/// the game, which is part of the contract as well.
pub const CAPTURE_SOCKET_NAME: &str = "wayland-hearth-capture";

/// Keyboard repeat advertised to clients.
const KEY_REPEAT_DELAY_MS: i32 = 600;
const KEY_REPEAT_RATE_HZ: i32 = 25;

/// Refresh rate assumed for an output whose mode reports none, in mHz.
const FALLBACK_REFRESH_MHZ: i32 = 60_000;

/// Delay between disabling the global of a removed output and destroying it,
/// so that clients racing to bind it do not fail.
const OUTPUT_GLOBAL_GRACE: Duration = Duration::from_secs(10);

/// Longest time a submitted frame may take to reach its output before the
/// output counts as stalled.
const PRESENTATION_DEADLINE: Duration = Duration::from_secs(1);

/// Upper bound of the retry delay after failed renders, in refresh intervals.
const MAX_RETRY_INTERVALS: u32 = 30;

/// The event loop's state: backend-independent compositor state, the
/// backend that drives the hardware or the virtual outputs, and the captures
/// of the game's picture.
pub struct State {
    pub hearth: Hearth,
    pub backend: Backend,
    pub captures: Captures,
}

pub struct Hearth {
    pub display_handle: DisplayHandle,
    /// The display of the capture clients. It has their globals alone, so
    /// that they find no other, nor another client theirs.
    pub capture_display: DisplayHandle,
    pub loop_handle: LoopHandle<'static, State>,
    loop_signal: LoopSignal,
    pub clock: Clock<Monotonic>,
    pub compositor_state: CompositorState,
    pub xdg_shell_state: XdgShellState,
    pub shm_state: ShmState,
    pub dmabuf_state: DmabufState,
    pub seat_state: SeatState<State>,
    pub seat: Seat<State>,
    pub toplevels: Vec<Toplevel>,
    pub games: HashMap<String, Game>,
    pub stage: Stage,
    /// Ends the running transition when its time is up.
    pub transition_timer: Option<RegistrationToken>,
    /// Ends the running dimming fade when its time is up.
    pub dim_timer: Option<RegistrationToken>,
    /// The shell's `hearth_shell_v1` object, while it exists.
    pub shell: Option<HearthShellV1>,
    /// The surface that should have keyboard focus; applied after each
    /// dispatch, since the seat needs the whole state to move focus.
    pub keyboard_focus: Option<WlSurface>,
    pub touch: Touch,
    pub controller_focus: ControllerFocus,
    /// Controller actions forwarded pressed to the shell and not released,
    /// with the number of controllers holding each.
    pub shell_pressed: HashMap<UiAction, u32>,
    /// The labels of the controller whose input was last forwarded to the
    /// shell: what the shell was told last, or is told on bind.
    pub button_labels: ButtonLabels,
    pub confirm: ConfirmChoice,
    pub inputplumber: InputPlumber,
    /// The controllers InputPlumber presents as gamepads, and their player
    /// numbers; the shell's objects of them exist while it is bound.
    pub controllers: Registry,
    /// Runs while InputPlumber may still bring the controllers back.
    pub interruption_timer: Option<RegistrationToken>,
    pub keyboards: Keyboards,
    pub controller_objects: HashMap<ControllerId, HearthControllerV1>,
    /// The raw input of one controller, while the shell reads it.
    pub input_stream: Option<InputStream>,
    /// The number of the next raw input stream, which the bridge tells from
    /// earlier ones.
    pub next_input_stream: u64,
    /// The last frame of the home toplevel of each output, shown after the
    /// shell's client disconnected (ADR 0017); at most one per output.
    pub retained_frames: Vec<RetainedFrame>,
    last_toplevel: ToplevelId,
    last_mapping: u64,
    game_disconnects: Sender<String>,
    pub displays: Displays,
    /// The shell's objects of the connected displays, while it is bound.
    pub display_objects: HashMap<DisplayId, HearthDisplayV1>,
    outputs: Vec<OutputEntry>,
    redraw_scheduled: bool,
    listening: bool,
    service: Service,
}

/// The state of the output of an enabled display. The entries are in the
/// connection order of their displays.
struct OutputEntry {
    display: DisplayId,
    output: Output,
    global: GlobalId,
    image: CompositorImage,
    redraw: Redraw,
    last_frame: u64,
    /// When the output last refreshed to show a frame, on `CLOCK_MONOTONIC`.
    refreshed: Option<Duration>,
    /// The refresh that shows what was drawn last, reached or to come.
    due: Duration,
    /// Since when the output has had work outstanding without showing a
    /// frame: a submitted frame not yet presented, or failing renders.
    stalled_since: Option<Instant>,
    failures: u32,
    first_frame_shown: bool,
    level: OutputLevel,
    /// Ends the running level fade when its time is up.
    level_timer: Option<RegistrationToken>,
    /// The black frame rendered at the end of a fade to 0; once it is on
    /// screen, the next redraw that finds nothing to draw turns the output
    /// off.
    black_frame: Option<FrameId>,
}

impl OutputEntry {
    fn next_frame(&mut self) -> FrameId {
        self.last_frame += 1;
        FrameId(self.last_frame)
    }

    /// Records that `frame` was rendered at `now` and awaits its completion.
    fn rendered(&mut self, frame: FrameId, now: Duration) {
        self.due = next_refresh(self.refreshed, refresh_interval(&self.output), now);
        if self.failures > 0 {
            tracing::info!(
                output = self.output.name(),
                failures = self.failures,
                "rendering recovered"
            );
            self.failures = 0;
        }
        self.redraw = Redraw::Pending {
            frame,
            queued: false,
        };
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Redraw {
    Idle,
    Queued,
    /// A frame was submitted, skipped for lack of damage, or failed; the
    /// output accepts a new one when `frame` completes.
    Pending {
        frame: FrameId,
        queued: bool,
    },
}

/// Identifies a frame of one output. A completion that arrives for a frame
/// the output no longer waits for, such as a page flip queued before the
/// session was paused, is ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameId(u64);

/// Per-client data: who the client is, and the compositor protocol's state.
pub struct ClientState {
    pub compositor: CompositorClientState,
    pub kind: ClientKind,
    /// Reports the disconnection of a game client to the event loop.
    game_disconnects: Option<Sender<String>>,
}

impl ClientData for ClientState {
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {
        if let (ClientKind::Game(instance_id), Some(sender)) = (&self.kind, &self.game_disconnects)
            && sender.send(instance_id.clone()).is_err()
        {
            tracing::error!(instance_id, "cannot report a game disconnection");
        }
    }
}

impl Hearth {
    pub fn new(
        display: &Display<State>,
        capture_display: &Display<State>,
        loop_handle: LoopHandle<'static, State>,
        loop_signal: LoopSignal,
        service: Service,
    ) -> anyhow::Result<Hearth> {
        let display_handle = display.handle();
        let compositor_state = CompositorState::new::<State>(&display_handle);
        let xdg_shell_state = XdgShellState::new::<State>(&display_handle);
        decoration_protocol::create_global(&display_handle);
        ViewporterState::new::<State>(&display_handle);
        let shm_state = ShmState::new::<State>(&display_handle, Vec::new());
        OutputManagerState::new_with_xdg_output::<State>(&display_handle);
        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(&display_handle, "seat0");
        seat.add_keyboard(Default::default(), KEY_REPEAT_DELAY_MS, KEY_REPEAT_RATE_HZ)?;
        SecurityContextState::new::<State, _>(&display_handle, |client| {
            client
                .get_data::<ClientState>()
                .is_some_and(|data| data.kind == ClientKind::Shell)
        });
        shell_protocol::create_global(&display_handle);
        game_protocol::create_global(&display_handle);
        let capture_display = capture_display.handle();
        // The formats of its buffers are those of `shm_state`.
        ShmState::new::<State>(&capture_display, Vec::new());
        capture_protocol::create_globals(&capture_display);

        let (game_disconnects, disconnections) = channel::channel::<String>();
        loop_handle
            .insert_source(disconnections, |event, _, state| {
                if let channel::Event::Msg(instance_id) = event {
                    state.hearth.game_disconnected(&instance_id);
                }
            })
            .map_err(|e| e.error)?;

        let controller_focus = ControllerFocus::Shell;
        let inputplumber = InputPlumber::start(
            &loop_handle,
            controller_focus,
            |event: Event, state: &mut State| state.hearth.bridge_event(event),
        )?;

        Ok(Hearth {
            display_handle,
            capture_display,
            loop_handle,
            loop_signal,
            clock: Clock::new(),
            compositor_state,
            xdg_shell_state,
            shm_state,
            dmabuf_state: DmabufState::new(),
            seat_state,
            seat,
            toplevels: Vec::new(),
            games: HashMap::new(),
            stage: Stage::new(Instant::now()),
            transition_timer: None,
            dim_timer: None,
            shell: None,
            keyboard_focus: None,
            touch: Touch::default(),
            controller_focus,
            shell_pressed: HashMap::new(),
            button_labels: ButtonLabels::Position,
            confirm: ConfirmChoice::default(),
            inputplumber,
            controllers: Registry::default(),
            interruption_timer: None,
            keyboards: Keyboards::default(),
            controller_objects: HashMap::new(),
            input_stream: None,
            next_input_stream: 0,
            retained_frames: Vec::new(),
            last_mapping: 0,
            last_toplevel: ToplevelId::default(),
            game_disconnects,
            displays: Displays::default(),
            display_objects: HashMap::new(),
            outputs: Vec::new(),
            redraw_scheduled: false,
            listening: false,
            service,
        })
    }

    /// Opens the Wayland sockets. Called once the outputs present at startup
    /// are configured, so no client ever sees an unrotated output.
    pub fn listen(
        &mut self,
        display: Display<State>,
        capture_display: Display<State>,
    ) -> anyhow::Result<()> {
        for (name, kind, display) in [
            (CAPTURE_SOCKET_NAME, ClientKind::Capture, capture_display),
            (SOCKET_NAME, ClientKind::Shell, display),
        ] {
            let socket = Resilient::new(ListeningSocketSource::with_name(name)?, name);
            self.loop_handle
                .insert_source(socket, move |stream, _, state| {
                    state.hearth.insert_client(stream, kind.clone());
                })
                .map_err(|e| e.error)?;
            display_source::insert(&self.loop_handle, display)?;
            tracing::info!(socket = name, "listening");
        }
        self.listening = true;
        self.check_ready();
        Ok(())
    }

    /// Accepts a client connected to the main socket (the shell), to that of
    /// the captures or to the socket of a security context.
    pub fn insert_client(&mut self, stream: UnixStream, kind: ClientKind) {
        let (display, game) = match &kind {
            ClientKind::Game(instance_id) => (&mut self.display_handle, Some(instance_id.clone())),
            ClientKind::Shell | ClientKind::Untrusted => (&mut self.display_handle, None),
            ClientKind::Capture => (&mut self.capture_display, None),
        };
        let data = ClientState {
            compositor: CompositorClientState::default(),
            kind,
            game_disconnects: game.is_some().then(|| self.game_disconnects.clone()),
        };
        if let Err(error) = display.insert_client(stream, Arc::new(data)) {
            tracing::warn!(%error, "rejected a client");
            return;
        }
        if let Some(instance_id) = game {
            self.game_connected(&instance_id);
        }
    }

    /// Announces the output of the enabled `display`, whose mode and panel
    /// transform are already set. A `dark` one starts at level 0, off.
    /// `outputs_changed` follows.
    pub fn add_output(&mut self, display: DisplayId, output: Output, dark: bool) {
        let global = output.create_global::<State>(&self.display_handle);
        let image = CompositorImage::new(logical_size(&output));
        tracing::info!(
            output = output.name(),
            size = %format_size(logical_size(&output)),
            transform = ?output.current_transform(),
            dark,
            "output enabled"
        );
        let now = Instant::now();
        let level = if dark {
            OutputLevel::dark(now)
        } else {
            OutputLevel::new(now)
        };
        let index = self.outputs.partition_point(|e| e.display < display);
        let entry = OutputEntry {
            display,
            output,
            global,
            image,
            redraw: Redraw::Idle,
            last_frame: 0,
            refreshed: None,
            due: Duration::ZERO,
            stalled_since: None,
            failures: 0,
            first_frame_shown: false,
            level,
            level_timer: None,
            black_frame: None,
        };
        self.outputs.insert(index, entry);
    }

    /// Withdraws an output that is disabled or disconnected.
    /// `outputs_changed` follows.
    pub fn remove_output(&mut self, output: &Output) {
        let Some(index) = self.outputs.iter().position(|e| &e.output == output) else {
            return;
        };
        let entry = self.outputs.remove(index);
        tracing::info!(output = output.name(), "output disabled");
        if let Some(timer) = entry.level_timer {
            self.loop_handle.remove(timer);
        }
        self.end_retained_frame_on(output);
        self.leave_output(output);
        self.display_handle
            .disable_global::<State>(entry.global.clone());
        let global = entry.global;
        let timer = self.loop_handle.insert_source(
            Timer::from_duration(OUTPUT_GLOBAL_GRACE),
            move |_, _, state| {
                state
                    .hearth
                    .display_handle
                    .remove_global::<State>(global.clone());
                TimeoutAction::Drop
            },
        );
        if let Err(error) = timer {
            tracing::error!(%error, "cannot schedule the removal of an output global");
        }
    }

    /// Follows a change of the outputs or of the primary one, which was
    /// `primary_before`: sets the outputs side by side, places everything
    /// again, and tells the shell of the primary output when it is another.
    pub fn outputs_changed(&mut self, primary_before: Option<&Output>) {
        let mut x = 0;
        for entry in &self.outputs {
            let location = Point::from((x, 0));
            entry
                .output
                .change_current_state(None, None, None, Some(location));
            x += logical_size(&entry.output).w;
        }
        if self.primary_output() != primary_before {
            if let Some(primary) = self.primary_output() {
                tracing::info!("primary-output output={}", primary.name());
            }
            shell_protocol::send_primary_output(self);
        }
        self.arrange();
        self.check_ready();
    }

    /// The enabled outputs, in connection order.
    pub fn outputs(&self) -> impl Iterator<Item = &Output> {
        self.outputs.iter().map(|e| &e.output)
    }

    /// The output of `display`, while it is enabled.
    pub fn output_of(&self, display: DisplayId) -> Option<&Output> {
        self.outputs
            .iter()
            .find(|e| e.display == display)
            .map(|e| &e.output)
    }

    /// The output that hosts screen 0, the overlays and the notices.
    pub fn primary_output(&self) -> Option<&Output> {
        self.output_of(self.displays.configuration().primary?)
    }

    /// The enabled outputs in the order the layout indexes them: the
    /// primary output first, then the others in connection order.
    pub fn layout_outputs(&self) -> impl Iterator<Item = &Output> {
        let primary = self.primary_output();
        primary
            .into_iter()
            .chain(self.outputs().filter(move |&o| Some(o) != primary))
    }

    /// The compositor's own image for `output`.
    pub fn compositor_image(&self, output: &Output) -> Option<&CompositorImage> {
        self.entry(output).map(|e| &e.image)
    }

    pub fn queue_redraw_all(&mut self) {
        let outputs: Vec<Output> = self.outputs().cloned().collect();
        for output in &outputs {
            self.queue_redraw(output);
        }
    }

    /// Asks for a frame of `output`; an output that is off shows none.
    pub fn queue_redraw(&mut self, output: &Output) {
        let Some(entry) = self.entry_mut(output).filter(|e| e.level.is_on()) else {
            return;
        };
        entry.redraw = match entry.redraw {
            Redraw::Idle | Redraw::Queued => Redraw::Queued,
            Redraw::Pending { frame, .. } => Redraw::Pending {
                frame,
                queued: true,
            },
        };
        if entry.redraw == Redraw::Queued && !self.redraw_scheduled {
            self.redraw_scheduled = true;
            self.loop_handle
                .insert_idle(|state| state.redraw_queued_outputs());
            // Idle callbacks run after the loop wakes up; make sure it does.
            self.loop_signal.wakeup();
        }
    }

    /// Completes `frame` at the vertical blank that follows it. `presented`
    /// is when it reached the output, on `CLOCK_MONOTONIC`, if it did.
    pub fn frame_done(&mut self, output: &Output, frame: FrameId, presented: Option<Duration>) {
        let Some(entry) = self.entry_mut(output) else {
            return;
        };
        let Redraw::Pending {
            frame: pending,
            queued,
        } = entry.redraw
        else {
            return;
        };
        if pending != frame {
            return;
        }
        if let Some(time) = presented {
            entry.stalled_since = None;
            entry.refreshed = Some(time);
            entry.due = time;
        }
        let black_shown = presented.is_some() && entry.black_frame.take() == Some(frame);
        if presented.is_some() && !entry.first_frame_shown {
            entry.first_frame_shown = true;
            let size = logical_size(&entry.output);
            tracing::info!(
                "first-frame output={} {}",
                entry.output.name(),
                format_size(size)
            );
        }
        entry.redraw = Redraw::Idle;
        if queued || black_shown {
            self.queue_redraw(output);
        }
        self.check_ready();
    }

    /// Gives up on the frame `output` waits for, whose completion will not
    /// come (the display was taken away). A late completion is ignored.
    pub fn abandon_frame(&mut self, output: &Output) {
        if let Some(entry) = self.entry_mut(output) {
            entry.redraw = Redraw::Idle;
            entry.stalled_since = None;
        }
    }

    /// Records that `frame` could not be shown and retries after a delay
    /// that grows with consecutive failures. The output counts as stalled
    /// until a frame is presented.
    pub fn frame_failed(&mut self, output: &Output, frame: FrameId, error: &anyhow::Error) {
        let Some(entry) = self.entry_mut(output) else {
            return;
        };
        if entry.failures == 0 {
            tracing::error!(output = output.name(), "cannot show a frame: {error:#}");
        }
        entry.failures = entry.failures.saturating_add(1);
        entry.stalled_since.get_or_insert_with(Instant::now);
        entry.redraw = Redraw::Pending {
            frame,
            queued: true,
        };
        let delay = refresh_interval(output) * entry.failures.min(MAX_RETRY_INTERVALS);
        self.schedule_completion(output, frame, delay);
    }

    /// The frame `output` waits for, if any.
    pub fn pending_frame(&self, output: &Output) -> Option<FrameId> {
        match self.entry(output)?.redraw {
            Redraw::Pending { frame, .. } => Some(frame),
            Redraw::Idle | Redraw::Queued => None,
        }
    }

    /// Whether `output` has yet to draw what changed on it.
    pub fn is_redraw_queued(&self, output: &Output) -> bool {
        self.entry(output).is_some_and(|e| {
            matches!(
                e.redraw,
                Redraw::Queued | Redraw::Pending { queued: true, .. }
            )
        })
    }

    /// The refresh that shows what `output` drew last, reached or to come,
    /// on `CLOCK_MONOTONIC`.
    pub fn due(&self, output: &Output) -> Duration {
        self.entry(output).map_or(Duration::ZERO, |e| e.due)
    }

    fn send_frame_callbacks(&self, output: &Output, layers: &[Layer]) {
        let time = self.clock.now();
        let throttle = Some(refresh_interval(output));
        for (tree, _) in self.visible_toplevels(layers).flat_map(Toplevel::trees) {
            send_frames_surface_tree(&tree, output, time, throttle, |_, _| Some(output.clone()));
        }
    }

    /// Completes `frame` after `delay`, for frames that reach no vertical
    /// blank: skipped for lack of damage, or failed.
    fn schedule_completion(&mut self, output: &Output, frame: FrameId, delay: Duration) {
        let completed = output.clone();
        let timer =
            self.loop_handle
                .insert_source(Timer::from_duration(delay), move |_, _, state| {
                    state.hearth.frame_done(&completed, frame, None);
                    TimeoutAction::Drop
                });
        if let Err(error) = timer {
            tracing::error!(%error, "cannot schedule a frame completion; redrawing now");
            if let Some(entry) = self.entry_mut(output) {
                entry.redraw = Redraw::Idle;
            }
            self.queue_redraw(output);
        }
    }

    /// Signals readiness once the socket listens and every output that is on
    /// shows its first frame.
    fn check_ready(&mut self) {
        let shown = |e: &OutputEntry| e.first_frame_shown || !e.level.is_on();
        if !self.listening || !self.outputs.iter().all(shown) {
            return;
        }
        if self.outputs.is_empty() && !self.service.is_ready() {
            tracing::warn!("no display connected");
        }
        self.service.ready();
    }

    /// An output that has shown no frame for longer than the presentation
    /// deadline while it had one to show, if any.
    pub fn stalled_output(&self) -> Option<&Output> {
        self.outputs
            .iter()
            .find(|e| {
                e.stalled_since
                    .is_some_and(|t| t.elapsed() > PRESENTATION_DEADLINE)
            })
            .map(|e| &e.output)
    }

    pub fn stopping(&self) {
        self.service.stopping();
    }

    /// An id no toplevel had before.
    pub fn next_toplevel_id(&mut self) -> ToplevelId {
        self.last_toplevel = self.last_toplevel.next();
        self.last_toplevel
    }

    /// A position in the sequence of mappings that no toplevel had before.
    pub fn next_mapping(&mut self) -> u64 {
        self.last_mapping += 1;
        self.last_mapping
    }

    pub fn is_on(&self, output: &Output) -> bool {
        self.entry(output).is_some_and(|e| e.level.is_on())
    }

    /// The level `output` shows at `now`.
    pub fn output_level(&self, output: &Output, now: Instant) -> f32 {
        self.entry(output).map_or(1.0, |e| e.level.value(now))
    }

    /// The outputs whose level is not settled at 1, with the level each is
    /// at or fading to.
    pub fn unsettled_levels(&self) -> impl Iterator<Item = (&Output, f32)> {
        let now = Instant::now();
        self.outputs
            .iter()
            .filter(move |e| !e.level.is_normal(now))
            .map(|e| (&e.output, e.level.target()))
    }

    /// The level `output` is at or fading to, unless it is settled at 1.
    pub fn unsettled_level(&self, output: &Output) -> Option<f32> {
        self.unsettled_levels()
            .find(|(candidate, _)| *candidate == output)
            .map(|(_, level)| level)
    }

    /// Starts a fade of `output` to `level`; the output is on.
    fn start_output_fade(&mut self, output: &Output, level: f32, duration: Duration) {
        let Some(entry) = self.entry_mut(output) else {
            return;
        };
        entry.level.fade_to(level, duration, Instant::now());
        entry.black_frame = None;
        if let Some(previous) = entry.level_timer.take() {
            self.loop_handle.remove(previous);
        }
        let ended = output.clone();
        let timer =
            self.loop_handle
                .insert_source(Timer::from_duration(duration), move |_, _, state| {
                    state.hearth.output_fade_ended(&ended);
                    TimeoutAction::Drop
                });
        match timer {
            Ok(token) => {
                if let Some(entry) = self.entry_mut(output) {
                    entry.level_timer = Some(token);
                }
            }
            Err(error) => {
                tracing::error!(%error, "cannot time a level fade; ending it now");
                self.output_fade_ended(output);
            }
        }
        self.queue_redraw(output);
    }

    /// Whether `output` is off while a fade to `level` asks for a picture,
    /// so it must be turned on before the fade starts.
    fn output_needs_power_on(&self, output: &Output, level: f32) -> bool {
        self.entry(output)
            .is_some_and(|e| e.level.needs_power_on(level))
    }

    /// Records that the fade of `output` has ended and queues a redraw. A
    /// level above 0 is reported once the output is on; 0 is reported once
    /// it is off.
    fn output_fade_ended(&mut self, output: &Output) {
        let Some(entry) = self.entry_mut(output) else {
            return;
        };
        entry.level_timer = None;
        entry.level.end_fade();
        let level = entry.level.target();
        let reported = (level > 0.0) == entry.level.is_on();
        tracing::info!(output = output.name(), level, "output level reached");
        if reported {
            shell_protocol::send_output_level(self, output, level);
        }
        self.queue_redraw(output);
    }

    /// Records that `output` was turned on for a fade.
    fn output_turned_on(&mut self, output: &Output) {
        if let Some(entry) = self.entry_mut(output) {
            entry.level.set_on(true);
            tracing::info!(output = output.name(), "output on");
        }
        self.queue_redraw(output);
    }

    /// Records that `output` was turned off: it shows no frame, and no
    /// frame is outstanding, until it is turned on.
    fn output_turned_off(&mut self, output: &Output) {
        let Some(entry) = self.entry_mut(output) else {
            return;
        };
        entry.level.set_on(false);
        entry.redraw = Redraw::Idle;
        entry.stalled_since = None;
        entry.failures = 0;
        entry.black_frame = None;
        tracing::info!(output = output.name(), "output off");
        shell_protocol::send_output_level(self, output, 0.0);
        self.check_ready();
    }

    /// Records that `output` could not be turned off: it stays on showing
    /// black, which is the level the shell is told.
    fn output_stays_on_black(&mut self, output: &Output) {
        if let Some(entry) = self.entry_mut(output) {
            entry.level.turn_off_failed();
        }
        shell_protocol::send_output_level(self, output, 0.0);
    }

    /// Whether `output` is on, at the end of a fade to 0.
    fn output_awaits_off(&self, output: &Output) -> bool {
        self.entry(output).is_some_and(|e| e.level.awaits_off())
    }

    /// Redraws the outputs whose level still moves.
    fn queue_redraw_fading_outputs(&mut self, now: Instant) {
        let fading: Vec<Output> = self
            .outputs
            .iter()
            .filter(|e| e.level.is_fading(now))
            .map(|e| e.output.clone())
            .collect();
        for output in &fading {
            self.queue_redraw(output);
        }
    }

    fn entry(&self, output: &Output) -> Option<&OutputEntry> {
        self.outputs.iter().find(|e| &e.output == output)
    }

    fn entry_mut(&mut self, output: &Output) -> Option<&mut OutputEntry> {
        self.outputs.iter_mut().find(|e| &e.output == output)
    }
}

impl State {
    /// Fades `output` to `level` in `duration`, turning it on first when it
    /// is off. An output that cannot be turned on starts no fade.
    pub fn set_output_level(&mut self, output: &Output, level: f32, duration: Duration) {
        if self.hearth.output_needs_power_on(output, level) {
            match self.backend.set_output_power(output, true) {
                Ok(()) => self.hearth.output_turned_on(output),
                Err(error) => {
                    tracing::error!(
                        output = output.name(),
                        "cannot turn the output on: {error:#}"
                    );
                    return;
                }
            }
        }
        self.hearth.start_output_fade(output, level, duration);
    }

    /// Returns every output to level 1, as the shell object is destroyed.
    pub fn restore_output_levels(&mut self) {
        let unsettled: Vec<Output> = self
            .hearth
            .unsettled_levels()
            .map(|(output, _)| output.clone())
            .collect();
        for output in &unsettled {
            self.set_output_level(output, 1.0, RESTORE_FADE);
        }
    }

    /// Turns `output` off, once its last frame has shown black; whether it
    /// is off now.
    fn turn_off_output(&mut self, output: &Output) -> bool {
        match self.backend.set_output_power(output, false) {
            Ok(()) => {
                self.hearth.output_turned_off(output);
                true
            }
            Err(error) => {
                tracing::error!(
                    output = output.name(),
                    "cannot turn the output off: {error:#}"
                );
                self.hearth.output_stays_on_black(output);
                false
            }
        }
    }

    fn redraw_queued_outputs(&mut self) {
        self.hearth.redraw_scheduled = false;
        // One instant for the whole pass: the layers, the output levels
        // and whether a level still fades after the frames are all read at
        // it, so a fade ending in between cannot leave its last frame
        // unfinished with nothing to draw the next.
        let now = Instant::now();
        let queued: Vec<Output> = self
            .hearth
            .outputs
            .iter()
            .filter(|e| e.redraw == Redraw::Queued)
            .map(|e| e.output.clone())
            .collect();
        let mut drawn = Vec::new();
        for output in queued {
            let Some(frame) = self.hearth.entry_mut(&output).map(OutputEntry::next_frame) else {
                continue;
            };
            let black = self.hearth.output_awaits_off(&output);
            let layers = self.hearth.output_layers(&output, now);
            let outcome = self
                .backend
                .render(&mut self.hearth, &output, frame, &layers, now);
            if black
                && matches!(outcome, Ok(RenderOutcome::NoDamage))
                && self.turn_off_output(&output)
            {
                continue;
            }
            let time = self.hearth.clock.now().into();
            let Some(entry) = self.hearth.entry_mut(&output) else {
                continue;
            };
            let interval = refresh_interval(&output);
            match outcome {
                Ok(RenderOutcome::Inactive) => {
                    entry.redraw = Redraw::Idle;
                    entry.stalled_since = None;
                    continue;
                }
                Ok(RenderOutcome::Submitted) => {
                    entry.rendered(frame, time);
                    entry.stalled_since.get_or_insert_with(Instant::now);
                    if black {
                        entry.black_frame = Some(frame);
                    }
                }
                Ok(RenderOutcome::NoDamage) => {
                    entry.rendered(frame, time);
                    entry.stalled_since = None;
                    self.hearth.schedule_completion(&output, frame, interval);
                }
                Err(error) => {
                    self.hearth.frame_failed(&output, frame, &error);
                    continue;
                }
            }
            self.hearth.send_frame_callbacks(&output, &layers);
            self.hearth.count_game_frames(&layers);
            drawn.push(output);
        }
        self.outputs_drawn(&drawn);
        // While the display is not ours nothing is drawn, so nothing is
        // queued again; the backend queues a redraw on its return.
        if self.backend.is_active() {
            if self.hearth.stage.is_animating() {
                self.hearth.queue_redraw_all();
            }
            self.hearth.queue_redraw_fading_in();
            self.hearth.queue_redraw_fading_outputs(now);
        }
    }

    /// Runs after every dispatch of the event loop: moves keyboard focus
    /// where the layout put it, cancels the touches it took a toplevel away
    /// from, tells the shell of a touch screen on the primary output, forgets
    /// the surfaces of clients that are gone, and sends the events queued for
    /// clients.
    pub fn after_dispatch(&mut self) {
        self.hearth.forget_dead_surfaces();
        if let Some(keyboard) = self.hearth.seat.get_keyboard()
            && keyboard.current_focus() != self.hearth.keyboard_focus
        {
            let focus = self.hearth.keyboard_focus.clone();
            keyboard.set_focus(self, focus, SERIAL_COUNTER.next_serial());
        }
        self.cancel_misplaced_touches();
        self.hearth.follow_primary_touch();
        let backend = &self.backend;
        self.hearth
            .retain_frames_held(|id| backend.holds_snapshot(id));
        let hearth = &self.hearth;
        self.backend
            .retain_snapshots(|id| hearth.wants_snapshot(id));
        self.captures.follow(&self.hearth, &self.backend);
        self.flush_clients();
    }

    /// Sends the events queued for clients.
    pub fn flush_clients(&mut self) {
        for display in [
            &mut self.hearth.display_handle,
            &mut self.hearth.capture_display,
        ] {
            if let Err(error) = display.flush_clients() {
                tracing::warn!(%error, "cannot flush clients");
            }
        }
    }
}

/// The size clients see: the current mode after the output transform.
pub fn logical_size(output: &Output) -> Size<i32, Logical> {
    let mode = output.current_mode().map(|m| m.size).unwrap_or_default();
    output
        .current_transform()
        .transform_size(mode)
        .to_logical(1)
}

fn refresh_interval(output: &Output) -> Duration {
    let refresh = output
        .current_mode()
        .map(|m| m.refresh)
        .filter(|&r| r > 0)
        .unwrap_or(FALLBACK_REFRESH_MHZ);
    Duration::from_micros(1_000_000_000 / refresh as u64)
}

/// The first refresh after `now` of a display that refreshed at `refreshed`
/// and does every `interval`.
fn next_refresh(refreshed: Option<Duration>, interval: Duration, now: Duration) -> Duration {
    let refreshed = refreshed.unwrap_or(now);
    let since = now.saturating_sub(refreshed).as_nanos();
    let passed = since / interval.as_nanos().max(1);
    let next = (passed + 1).saturating_mul(interval.as_nanos());
    refreshed + Duration::from_nanos(u64::try_from(next).unwrap_or(u64::MAX))
}

fn format_size(size: Size<i32, Logical>) -> String {
    format!("{}x{}", size.w, size.h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_refresh_follows_the_last_one_seen() {
        let ms = Duration::from_millis;
        let next = |refreshed, now| next_refresh(refreshed, ms(10), ms(now));
        assert_eq!(next(Some(ms(100)), 100), ms(110));
        assert_eq!(next(Some(ms(100)), 109), ms(110));
        assert_eq!(next(Some(ms(100)), 110), ms(120));
        // An output that drew nothing for long keeps its beat.
        assert_eq!(next(Some(ms(105)), 3000), ms(3005));
        // The time of a refresh is told ahead of it by some drivers.
        assert_eq!(next(Some(ms(105)), 100), ms(115));
        assert_eq!(next(None, 100), ms(110));
    }
}
