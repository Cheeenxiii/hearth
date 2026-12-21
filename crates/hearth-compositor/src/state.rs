//! Compositor state shared by both backends: outputs, clients, the seat and
//! frame scheduling.

use std::collections::HashMap;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use smithay::desktop::{Space, Window};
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

use crate::accept::Resilient;
use crate::backend::{Backend, RenderOutcome};
use crate::input::inputplumber::InputPlumber;
use crate::input::{ButtonLabels, ControllerEvent, ControllerFocus, UiAction};
use crate::layout::Layer;
use crate::protocols::hearth_shell::hearth_shell_v1::HearthShellV1;
use crate::scene::CompositorImage;
use crate::service::Service;
use crate::stage::Stage;
use crate::windows::{ClientKind, Game, Toplevel};
use crate::{display_source, game_protocol, shell_protocol};

/// Name of the Wayland socket in `$XDG_RUNTIME_DIR`. It is part of the
/// session's contract: client units set `WAYLAND_DISPLAY` to it.
pub const SOCKET_NAME: &str = "wayland-hearth";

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

/// The event loop's state: backend-independent compositor state and the
/// backend that drives the hardware or the virtual outputs.
pub struct State {
    pub hearth: Hearth,
    pub backend: Backend,
}

pub struct Hearth {
    pub display_handle: DisplayHandle,
    pub loop_handle: LoopHandle<'static, State>,
    loop_signal: LoopSignal,
    pub clock: Clock<Monotonic>,
    pub space: Space<Window>,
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
    /// The shell's `hearth_shell_v1` object, while it exists.
    pub shell: Option<HearthShellV1>,
    /// The surface that should have keyboard focus; applied after each
    /// dispatch, since the seat needs the whole state to move focus.
    pub keyboard_focus: Option<WlSurface>,
    pub controller_focus: ControllerFocus,
    /// Controller actions forwarded pressed to the shell and not released,
    /// with the number of controllers holding each.
    pub shell_pressed: HashMap<UiAction, u32>,
    /// The labels of the controller whose input was last forwarded to the
    /// shell: what the shell was told last, or is told on bind.
    pub button_labels: ButtonLabels,
    pub inputplumber: InputPlumber,
    game_disconnects: Sender<String>,
    outputs: Vec<OutputEntry>,
    /// The output the shell chose with `set_primary_output`; always a
    /// connected one, since unplugging it clears the choice. It outlives
    /// the shell object, so a restarting shell does not move the screens.
    primary_choice: Option<Output>,
    redraw_scheduled: bool,
    listening: bool,
    service: Service,
}

/// Per-output state, in connection order.
struct OutputEntry {
    output: Output,
    global: GlobalId,
    image: CompositorImage,
    redraw: Redraw,
    last_frame: u64,
    /// Since when the output has had work outstanding without showing a
    /// frame: a submitted frame not yet presented, or failing renders.
    stalled_since: Option<Instant>,
    failures: u32,
    first_frame_shown: bool,
}

impl OutputEntry {
    fn next_frame(&mut self) -> FrameId {
        self.last_frame += 1;
        FrameId(self.last_frame)
    }

    /// Records that `frame` was rendered and now awaits its completion.
    fn rendered(&mut self, frame: FrameId) {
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
        loop_handle: LoopHandle<'static, State>,
        loop_signal: LoopSignal,
        service: Service,
    ) -> anyhow::Result<Hearth> {
        let display_handle = display.handle();
        let compositor_state = CompositorState::new::<State>(&display_handle);
        let xdg_shell_state = XdgShellState::new::<State>(&display_handle);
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
            |event: ControllerEvent, state: &mut State| {
                state.hearth.shell_input(event.input, event.labels);
            },
        )?;

        Ok(Hearth {
            display_handle,
            loop_handle,
            loop_signal,
            clock: Clock::new(),
            space: Space::default(),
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
            shell: None,
            keyboard_focus: None,
            controller_focus,
            shell_pressed: HashMap::new(),
            button_labels: ButtonLabels::Position,
            inputplumber,
            game_disconnects,
            outputs: Vec::new(),
            primary_choice: None,
            redraw_scheduled: false,
            listening: false,
            service,
        })
    }

    /// Opens the Wayland socket. Called once the outputs present at startup
    /// are configured, so no client ever sees an unrotated output.
    pub fn listen(&mut self, display: Display<State>) -> anyhow::Result<()> {
        let socket = Resilient::new(ListeningSocketSource::with_name(SOCKET_NAME)?, SOCKET_NAME);
        self.loop_handle
            .insert_source(socket, |stream, _, state| {
                state.hearth.insert_client(stream, ClientKind::Shell);
            })
            .map_err(|e| e.error)?;
        display_source::insert(&self.loop_handle, display)?;
        tracing::info!(socket = SOCKET_NAME, "listening");
        self.listening = true;
        self.check_ready();
        Ok(())
    }

    /// Accepts a client connected to the main socket (the shell) or to the
    /// socket of a security context.
    pub fn insert_client(&mut self, stream: UnixStream, kind: ClientKind) {
        let game = match &kind {
            ClientKind::Game(instance_id) => Some(instance_id.clone()),
            ClientKind::Shell | ClientKind::Untrusted => None,
        };
        let data = ClientState {
            compositor: CompositorClientState::default(),
            kind,
            game_disconnects: game.is_some().then(|| self.game_disconnects.clone()),
        };
        if let Err(error) = self.display_handle.insert_client(stream, Arc::new(data)) {
            tracing::warn!(%error, "rejected a client");
            return;
        }
        if let Some(instance_id) = game {
            self.game_connected(&instance_id);
        }
    }

    /// Adds an output whose mode and panel transform are already set.
    /// It is placed to the right of the existing outputs.
    pub fn add_output(&mut self, output: Output) {
        let primary = self.primary_output().cloned();
        let location = Point::from((self.layout_width(), 0));
        output.change_current_state(None, None, None, Some(location));
        let global = output.create_global::<State>(&self.display_handle);
        self.space.map_output(&output, location);
        let image = CompositorImage::new(logical_size(&output));
        tracing::info!(
            output = output.name(),
            size = %format_size(logical_size(&output)),
            transform = ?output.current_transform(),
            "output connected"
        );
        self.outputs.push(OutputEntry {
            output: output.clone(),
            global,
            image,
            redraw: Redraw::Idle,
            last_frame: 0,
            stalled_since: None,
            failures: 0,
            first_frame_shown: false,
        });
        self.primary_maybe_changed(primary.as_ref());
    }

    /// Removes a disconnected output and moves its windows to the new
    /// primary output.
    pub fn remove_output(&mut self, output: &Output) {
        let Some(index) = self.outputs.iter().position(|e| &e.output == output) else {
            return;
        };
        let primary = self.primary_output().cloned();
        if self.primary_choice.as_ref() == Some(output) {
            self.primary_choice = None;
        }
        let entry = self.outputs.remove(index);
        tracing::info!(output = output.name(), "output disconnected");
        self.space.unmap_output(output);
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

        let mut x = 0;
        for entry in &self.outputs {
            let location = Point::from((x, 0));
            entry
                .output
                .change_current_state(None, None, None, Some(location));
            self.space.map_output(&entry.output, location);
            x += logical_size(&entry.output).w;
        }
        self.primary_maybe_changed(primary.as_ref());
        self.check_ready();
    }

    /// The connected outputs, in connection order.
    pub fn outputs(&self) -> impl Iterator<Item = &Output> {
        self.outputs.iter().map(|e| &e.output)
    }

    /// The output that hosts screen 0, the overlays and the notices: the
    /// shell's choice while it is connected, else the first connected one.
    pub fn primary_output(&self) -> Option<&Output> {
        self.primary_choice
            .as_ref()
            .or_else(|| self.outputs().next())
    }

    /// The connected outputs in the order the layout indexes them: the
    /// primary output first, then the others in connection order.
    pub fn layout_outputs(&self) -> impl Iterator<Item = &Output> {
        let primary = self.primary_output();
        primary
            .into_iter()
            .chain(self.outputs().filter(move |&o| Some(o) != primary))
    }

    /// Makes `output` the primary output while it is connected; `None`, or
    /// an output that is not connected, restores the default.
    pub fn choose_primary_output(&mut self, output: Option<Output>) {
        let primary = self.primary_output().cloned();
        self.primary_choice = output.filter(|o| self.entry(o).is_some());
        self.primary_maybe_changed(primary.as_ref());
    }

    /// Places everything again, and tells the shell of the primary output
    /// when it is no longer `before`.
    fn primary_maybe_changed(&mut self, before: Option<&Output>) {
        if self.primary_output() != before {
            if let Some(primary) = self.primary_output() {
                tracing::info!(output = primary.name(), "primary output");
            }
            shell_protocol::send_primary_output(self);
        }
        self.arrange();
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

    pub fn queue_redraw(&mut self, output: &Output) {
        let Some(entry) = self.entry_mut(output) else {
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
    /// is true when it reached the output.
    pub fn frame_done(&mut self, output: &Output, frame: FrameId, presented: bool) {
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
        if presented {
            entry.stalled_since = None;
        }
        if presented && !entry.first_frame_shown {
            entry.first_frame_shown = true;
            let size = logical_size(&entry.output);
            tracing::info!(
                "first-frame output={} {}",
                entry.output.name(),
                format_size(size)
            );
        }
        entry.redraw = Redraw::Idle;
        if queued {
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

    fn send_frame_callbacks(&self, output: &Output, layers: &[Layer]) {
        let time = self.clock.now();
        let throttle = Some(refresh_interval(output));
        for window in self.visible_windows(layers) {
            window.send_frame(output, time, throttle, |_, _| Some(output.clone()));
        }
    }

    /// Completes `frame` after `delay`, for frames that reach no vertical
    /// blank: skipped for lack of damage, or failed.
    fn schedule_completion(&mut self, output: &Output, frame: FrameId, delay: Duration) {
        let completed = output.clone();
        let timer =
            self.loop_handle
                .insert_source(Timer::from_duration(delay), move |_, _, state| {
                    state.hearth.frame_done(&completed, frame, false);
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

    /// Signals readiness once the socket listens and every output shows its
    /// first frame.
    fn check_ready(&mut self) {
        if !self.listening || !self.outputs.iter().all(|e| e.first_frame_shown) {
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

    fn layout_width(&self) -> i32 {
        self.outputs.iter().map(|e| logical_size(&e.output).w).sum()
    }

    fn entry(&self, output: &Output) -> Option<&OutputEntry> {
        self.outputs.iter().find(|e| &e.output == output)
    }

    fn entry_mut(&mut self, output: &Output) -> Option<&mut OutputEntry> {
        self.outputs.iter_mut().find(|e| &e.output == output)
    }
}

impl State {
    fn redraw_queued_outputs(&mut self) {
        self.hearth.redraw_scheduled = false;
        let queued: Vec<Output> = self
            .hearth
            .outputs
            .iter()
            .filter(|e| e.redraw == Redraw::Queued)
            .map(|e| e.output.clone())
            .collect();
        for output in queued {
            let Some(frame) = self.hearth.entry_mut(&output).map(OutputEntry::next_frame) else {
                continue;
            };
            let layers = self.hearth.output_layers(&output);
            let outcome = self
                .backend
                .render(&mut self.hearth, &output, frame, &layers);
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
                    entry.rendered(frame);
                    entry.stalled_since.get_or_insert_with(Instant::now);
                }
                Ok(RenderOutcome::NoDamage) => {
                    entry.rendered(frame);
                    entry.stalled_since = None;
                    self.hearth.schedule_completion(&output, frame, interval);
                }
                Err(error) => {
                    self.hearth.frame_failed(&output, frame, &error);
                    continue;
                }
            }
            self.hearth.send_frame_callbacks(&output, &layers);
        }
        self.hearth.space.refresh();
        if self.hearth.stage.is_animating(Instant::now()) {
            self.hearth.queue_redraw_all();
        }
    }

    /// Runs after every dispatch of the event loop: moves keyboard focus
    /// where the layout put it, and sends the events queued for clients.
    pub fn after_dispatch(&mut self) {
        if let Some(keyboard) = self.hearth.seat.get_keyboard()
            && keyboard.current_focus() != self.hearth.keyboard_focus
        {
            let focus = self.hearth.keyboard_focus.clone();
            keyboard.set_focus(self, focus, SERIAL_COUNTER.next_serial());
        }
        if let Err(error) = self.hearth.display_handle.flush_clients() {
            tracing::warn!(%error, "cannot flush clients");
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

fn format_size(size: Size<i32, Logical>) -> String {
    format!("{}x{}", size.w, size.h)
}
