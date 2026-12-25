//! Toplevels, games and focus: applies the layout to clients.
//!
//! Who a toplevel belongs to comes from its client's security context: a
//! client outside any context is the shell; a client in a context with
//! sandbox engine `org.hearth`, `org.hearth.app` for an app or
//! `org.hearth.pointer` for a program with a pointer, and an instance id is
//! that game; any other client is never shown.

use std::cell::Cell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::utils::{output_update, under_from_surface_tree};
use smithay::desktop::{Window, WindowSurfaceType};
use smithay::output::Output;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_output::{self, WlOutput};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, Size};
use smithay::wayland::compositor::{TraversalAction, with_surface_tree_downward};
use smithay::wayland::security_context::SecurityContext;
use smithay::wayland::shell::xdg::ToplevelSurface;

use crate::game_protocol;
use crate::input::{
    ButtonLabels, ConfirmChoice, ConfirmPlace, ControllerFocus, InputSource, ShellInput, UiAction,
    monotonic_ms,
};
use crate::layout::{self, Entry, Fit, Layer, Placement, Role};
use crate::popups::Popup;
use crate::retained::ToplevelId;
use crate::shell_protocol::{self, ShellRole};
use crate::stage::{DIM_FADE, Foreground, Request, TRANSITION, eased_progress};
use crate::state::{ClientState, Hearth, logical_size};

/// Sandbox engine of the security contexts the shell creates for games.
const GAME_SANDBOX_ENGINE: &str = "org.hearth";
/// The same for apps, which are games but for what [`crate::activity`] says.
const APP_SANDBOX_ENGINE: &str = "org.hearth.app";
/// The same for programs with a pointer, which are games but for what
/// [`crate::input::pointer`] says.
const POINTER_SANDBOX_ENGINE: &str = "org.hearth.pointer";

/// How long a program with a pointer is without a window before home takes its place: more
/// than it takes to open the next page of an installer.
const WINDOWLESS: Duration = Duration::from_secs(1);

/// What a program is, beyond a game.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    #[default]
    Game,
    App,
    /// Played with a pointer, which a controller moves.
    WithPointer,
}

/// Who a client is, from its security context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientKind {
    Shell,
    Game {
        instance_id: String,
        program: Program,
    },
    Untrusted,
}

impl ClientKind {
    pub fn from_security_context(context: Option<&SecurityContext>) -> ClientKind {
        let Some(context) = context else {
            return ClientKind::Shell;
        };
        let program = match context.sandbox_engine.as_deref() {
            Some(GAME_SANDBOX_ENGINE) => Program::Game,
            Some(APP_SANDBOX_ENGINE) => Program::App,
            Some(POINTER_SANDBOX_ENGINE) => Program::WithPointer,
            _ => return ClientKind::Untrusted,
        };
        match &context.instance_id {
            Some(instance_id) if !instance_id.is_empty() => ClientKind::Game {
                instance_id: instance_id.clone(),
                program,
            },
            _ => ClientKind::Untrusted,
        }
    }
}

/// A toplevel and what the compositor knows about it.
#[derive(Debug)]
pub struct Toplevel {
    pub id: ToplevelId,
    pub window: Window,
    pub kind: ClientKind,
    /// Its popups, in the order they were opened.
    pub popups: Vec<Popup>,
    /// Whether the client asked to be fullscreen.
    pub fullscreen: bool,
    /// The output asked for with `xdg_toplevel.set_fullscreen`.
    pub requested_output: Option<Output>,
    /// A request of the client asks for a configure, even one that changes
    /// nothing.
    configure_due: Cell<bool>,
    pub mapped: bool,
    /// Where the toplevel was last mapped in the sequence of all mappings;
    /// 0 for one that never was.
    pub mapping: u64,
    /// When the toplevel began to fade in, while it does.
    fade_in: Option<Instant>,
    /// Where the layout puts the toplevel, as of the last arrangement.
    pub placement: Option<Placement>,
    /// Identifies the black behind a game's picture across frames.
    pub backdrop: Id,
    /// The surfaces of its tree when they were last put on its output, so
    /// that one taken out of the tree since leaves that output.
    surfaces: Vec<WlSurface>,
}

impl Toplevel {
    pub fn surface(&self) -> Option<&WlSurface> {
        self.window.toplevel().map(ToplevelSurface::wl_surface)
    }

    /// The surface that takes touches at `position` of the root surface, in
    /// the topmost of the trees there, and where it is in the root surface.
    pub fn surface_under(
        &self,
        position: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let kinds = WindowSurfaceType::TOPLEVEL | WindowSurfaceType::SUBSURFACE;
        self.trees().into_iter().find_map(|(tree, origin)| {
            let (surface, offset) = under_from_surface_tree(&tree, position, origin, kinds)?;
            Some((surface, offset.to_f64()))
        })
    }

    /// Whether the toplevel is a window of a game that chooses its own size.
    fn is_windowed_game(&self) -> bool {
        matches!(self.kind, ClientKind::Game { .. }) && !self.fullscreen
    }

    /// Whether the toplevel's own surface hides everything behind the window.
    pub fn is_opaque(&self) -> bool {
        let geometry = self.window.geometry();
        self.surface()
            .and_then(|surface| {
                with_renderer_surface_state(surface, |state| {
                    state
                        .opaque_regions()
                        .is_some_and(|regions| regions.iter().any(|r| r.contains_rect(geometry)))
                })
            })
            .unwrap_or(false)
    }

    /// Whether the toplevel is still fading in.
    pub fn is_fading_in(&self) -> bool {
        self.fade_in.is_some()
    }

    fn opacity(&self, now: Instant) -> f32 {
        self.fade_in
            .map_or(1.0, |started| eased_progress(started, now, TRANSITION))
    }

    /// Whether the client of the toplevel is still connected.
    pub fn client_connected(&self) -> bool {
        self.surface().is_some_and(|s| s.client().is_some())
    }
}

/// A connected game, by instance id.
#[derive(Debug, Default)]
pub struct Game {
    program: Program,
    connections: usize,
    mapped: bool,
    /// When its last window closed, until another is mapped.
    windowless_since: Option<Instant>,
    /// The most lines of an output that its clients are told of.
    display_height: Option<u32>,
    /// It has drawn a picture that no output has shown.
    drew: bool,
    /// The pictures of it that were shown.
    frames: u32,
}

impl Hearth {
    pub fn add_toplevel(&mut self, surface: ToplevelSurface, kind: ClientKind) {
        let id = self.next_toplevel_id();
        self.toplevels.push(Toplevel {
            id,
            window: Window::new_wayland_window(surface),
            kind,
            popups: Vec::new(),
            fullscreen: false,
            requested_output: None,
            configure_due: Cell::new(false),
            mapped: false,
            mapping: 0,
            fade_in: None,
            placement: None,
            backdrop: Id::new(),
            surfaces: Vec::new(),
        });
        self.arrange();
    }

    pub fn remove_toplevel(&mut self, surface: &ToplevelSurface) {
        let Some(index) = self
            .toplevels
            .iter()
            .position(|t| t.window.toplevel() == Some(surface))
        else {
            return;
        };
        let removed = self.toplevels.remove(index);
        removed.popups.iter().for_each(Popup::dismiss);
        self.leave_all_outputs(&removed.surfaces);
        self.arrange();
        if removed.mapped {
            self.window_closed(&removed.kind);
        }
    }

    /// Follows a request of the client to be fullscreen, on `output` if it
    /// names one, or to be so no more.
    pub fn request_fullscreen(
        &mut self,
        surface: &ToplevelSurface,
        fullscreen: bool,
        output: Option<Output>,
    ) {
        if let Some(toplevel) = self
            .toplevels
            .iter_mut()
            .find(|t| t.window.toplevel() == Some(surface))
        {
            toplevel.fullscreen = fullscreen;
            toplevel.requested_output = output;
        }
        self.answer_state_request(surface);
    }

    /// Answers a request about the state of `surface`, which the layout may
    /// leave as it is, with a configure.
    pub fn answer_state_request(&mut self, surface: &ToplevelSurface) {
        if let Some(toplevel) = self
            .toplevels
            .iter()
            .find(|t| t.window.toplevel() == Some(surface))
        {
            toplevel.configure_due.set(true);
        }
        self.arrange();
    }

    /// Follows a commit on `surface`, in the tree of the toplevel surface
    /// `root`: sends the initial configure on the first commit of the root,
    /// notices when the root gains or loses its buffer, and puts the
    /// surfaces of the tree on the toplevel's output.
    pub fn toplevel_committed(&mut self, root: &WlSurface, surface: &WlSurface) {
        let Some(index) = self
            .toplevels
            .iter()
            .position(|t| t.surface() == Some(root))
        else {
            return;
        };
        let window = self.toplevels[index].window.clone();
        window.on_commit();
        if let Some(toplevel) = window.toplevel()
            && !toplevel.is_initial_configure_sent()
        {
            if surface == root {
                self.arrange();
                toplevel.send_configure();
            }
            return;
        }

        let mapped = with_renderer_surface_state(root, |s| s.buffer().is_some()).unwrap_or(false);
        if self.toplevels[index].mapped == mapped {
            self.send_surface_outputs(index);
            self.queue_redraw_showing(index);
            return;
        }
        self.toplevels[index].mapped = mapped;
        self.toplevels[index].fade_in = None;
        let kind = self.toplevels[index].kind.clone();
        if mapped {
            self.raise_mapped(index);
            if let ClientKind::Game { instance_id, .. } = kind {
                self.game_toplevel_mapped(&instance_id);
            }
            self.fade_in_first_home();
        } else {
            self.window_closed(&kind);
        }
        self.arrange();
    }

    /// Puts the toplevel at `index`, which has just been mapped, above the
    /// toplevels mapped before it.
    fn raise_mapped(&mut self, index: usize) {
        self.toplevels[index].mapping = self.next_mapping();
        self.raise(index);
    }

    /// Puts the toplevel at `index` above all others, and the toplevels that
    /// belong to it above it.
    fn raise(&mut self, index: usize) {
        let ranks: HashMap<ToplevelId, usize> = self
            .toplevels
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let distance = if i == index {
                    0
                } else {
                    self.owners(i).position(|owner| owner == index)? + 1
                };
                Some((t.id, distance))
            })
            .collect();
        self.toplevels.sort_by_key(|t| ranks.get(&t.id).copied());
    }

    /// Follows a change of the parent of a toplevel, which stays above the
    /// toplevels it belongs to.
    pub fn parent_changed(&mut self, surface: &ToplevelSurface) {
        let index = self
            .toplevels
            .iter()
            .position(|t| t.window.toplevel() == Some(surface));
        if let Some(index) = index
            && self.owners(index).any(|owner| owner > index)
        {
            self.raise(index);
        }
        self.arrange();
    }

    /// The toplevels that toplevel `index` belongs to, nearest first, as its
    /// client says with `xdg_toplevel.set_parent`. Smithay refuses a circle.
    fn owners(&self, index: usize) -> impl Iterator<Item = usize> {
        let owner = |&index: &usize| {
            let parent = self.toplevels[index].window.toplevel()?.parent()?;
            self.toplevels
                .iter()
                .position(|t| t.surface() == Some(&parent))
        };
        std::iter::successors(owner(&index), owner)
    }

    /// The main window that toplevel `index` is a dialog of: the nearest
    /// mapped one it belongs to that is no dialog itself. None for a
    /// fullscreen window and for what is not a game's.
    pub fn dialog_of(&self, index: usize) -> Option<usize> {
        if !self.toplevels[index].is_windowed_game() {
            return None;
        }
        let mut main = None;
        for owner in self.owners(index) {
            let toplevel = &self.toplevels[owner];
            if toplevel.mapped {
                main = Some(owner);
                if !toplevel.is_windowed_game() {
                    break;
                }
            }
        }
        main
    }

    /// How the picture of toplevel `index` is drawn in `place`.
    pub fn fit(&self, index: usize, place: Rectangle<i32, Logical>) -> Fit {
        let size = |index: usize| self.toplevels[index].window.geometry().size;
        match self.dialog_of(index) {
            Some(main) => layout::fit_dialog(size(index), size(main), place),
            None => layout::fit(size(index), place),
        }
    }

    /// The point of the root surface of toplevel `index` drawn at `position`
    /// of the output it is placed on.
    pub fn root_position(
        &self,
        index: usize,
        position: Point<f64, Logical>,
    ) -> Option<Point<f64, Logical>> {
        let toplevel = &self.toplevels[index];
        let fit = self.fit(index, toplevel.placement?.rect);
        let in_picture = (position - fit.origin.to_f64()).downscale(fit.scale);
        Some(in_picture + toplevel.window.geometry().loc.to_f64())
    }

    /// Whether toplevel `index` covers `position` of its `place`: a dialog
    /// where its picture or something it shows beyond it is, the keyboard
    /// where it takes input, any other all of it, as a game is on black.
    fn covers(
        &self,
        index: usize,
        place: Rectangle<i32, Logical>,
        position: Point<f64, Logical>,
    ) -> bool {
        let toplevel = &self.toplevels[index];
        let takes_input = || {
            self.root_position(index, position)
                .is_some_and(|position| toplevel.surface_under(position).is_some())
        };
        if self.role(toplevel) == Role::Keyboard {
            return takes_input();
        }
        if self.dialog_of(index).is_none() {
            return place.to_f64().contains(position);
        }
        let fit = self.fit(index, place);
        let size = toplevel.window.geometry().size.to_f64().upscale(fit.scale);
        Rectangle::new(fit.origin, size.to_i32_round())
            .to_f64()
            .contains(position)
            || takes_input()
    }

    /// Starts the fade-in of the toplevel just mapped, the last one, when it
    /// is the home of an output where none has faded in yet: it fades in
    /// over the compositor's image or the retained frame there.
    fn fade_in_first_home(&mut self) {
        let Some((new, others)) = self.toplevels.split_last() else {
            return;
        };
        let started = Instant::now();
        let entries = self.entries(started);
        let Some(output) = layout::shown_home(&entries, others.len()) else {
            return;
        };
        let before = &entries[..others.len()];
        let shows_home = others.iter().enumerate().any(|(index, t)| {
            !t.is_fading_in() && layout::shown_home(before, index) == Some(output)
        });
        if shows_home {
            return;
        }
        let id = new.id;
        let timer =
            self.loop_handle
                .insert_source(Timer::from_duration(TRANSITION), move |_, _, state| {
                    state.hearth.end_fade_in(id, started);
                    TimeoutAction::Drop
                });
        match timer {
            Ok(_) => {
                if let Some(toplevel) = self.toplevels.last_mut() {
                    toplevel.fade_in = Some(started);
                }
            }
            Err(error) => tracing::error!(%error, "cannot time a fade-in; showing home at once"),
        }
    }

    /// Ends the fade-in of toplevel `id` that began at `started`, unless it
    /// was unmapped since.
    fn end_fade_in(&mut self, id: ToplevelId, started: Instant) {
        if let Some(toplevel) = self
            .toplevels
            .iter_mut()
            .find(|t| t.id == id && t.fade_in == Some(started))
        {
            toplevel.fade_in = None;
            tracing::info!("home faded in");
            self.arrange();
        }
    }

    /// Redraws the outputs that show a home fading in.
    pub fn queue_redraw_fading_in(&mut self) {
        let fading: Vec<usize> = (0..self.toplevels.len())
            .filter(|&index| self.toplevels[index].is_fading_in())
            .collect();
        for index in fading {
            self.queue_redraw_showing(index);
        }
    }

    pub fn game_connected(&mut self, instance_id: &str, program: Program) {
        let games = self.games.len();
        let game = self.games.entry(instance_id.to_owned()).or_default();
        game.program = program;
        game.connections += 1;
        if self.games.len() != games {
            self.games_changed();
        }
    }

    /// A client of game `instance_id` disconnected; when it was the game's
    /// last connection, the game is gone.
    pub fn game_disconnected(&mut self, instance_id: &str) {
        let Some(game) = self.games.get_mut(instance_id) else {
            return;
        };
        game.connections = game.connections.saturating_sub(1);
        if game.connections > 0 {
            return;
        }
        self.games.remove(instance_id);
        self.games_changed();
        self.game_gone(instance_id);
    }

    fn game_gone(&mut self, instance_id: &str) {
        tracing::info!(instance_id, "game gone");
        shell_protocol::send_game_gone(self, instance_id);
        let request = self.stage.game_gone(instance_id, Instant::now());
        self.foreground_requested(request);
    }

    /// A window of a client of this `kind` closed. A program with a pointer that has none
    /// left for [`WINDOWLESS`] is gone until it maps one: it may work on for long, or its
    /// background processes stay connected, with nothing to show.
    fn window_closed(&mut self, kind: &ClientKind) {
        let ClientKind::Game { instance_id, .. } = kind else {
            return;
        };
        let has_window = (self.toplevels.iter()).any(|t| t.mapped && t.kind == *kind);
        let Some(game) = self
            .games
            .get_mut(instance_id)
            .filter(|game| game.program == Program::WithPointer && !has_window)
        else {
            return;
        };
        let closed = Instant::now();
        game.windowless_since = Some(closed);
        let instance_id = instance_id.clone();
        let timer =
            self.loop_handle
                .insert_source(Timer::from_duration(WINDOWLESS), move |_, _, state| {
                    state.hearth.still_windowless(&instance_id, closed);
                    TimeoutAction::Drop
                });
        if let Err(error) = timer {
            tracing::error!(%error, "cannot time the next window of a program");
        }
    }

    fn still_windowless(&mut self, instance_id: &str, since: Instant) {
        if let Some(game) = self
            .games
            .get_mut(instance_id)
            .filter(|game| game.windowless_since == Some(since))
        {
            game.windowless_since = None;
            game.mapped = false;
            self.game_gone(instance_id);
        }
    }

    fn game_toplevel_mapped(&mut self, instance_id: &str) {
        let game = self.games.entry(instance_id.to_owned()).or_default();
        game.windowless_since = None;
        if game.mapped {
            return;
        }
        game.mapped = true;
        tracing::info!(instance_id, "game mapped");
        shell_protocol::send_game_mapped(self, instance_id);
        let request = self.stage.game_mapped(instance_id, Instant::now());
        self.foreground_requested(request);
    }

    /// Shows the game `instance_id` outputs of at most `height` lines from now on.
    pub fn set_display_height(&mut self, instance_id: &str, height: u32) {
        if let Some(game) = self.games.get_mut(instance_id)
            && game.display_height != Some(height)
        {
            tracing::info!(instance_id, height, "smaller outputs offered");
            game.display_height = Some(height);
        }
    }

    /// Tells a client of a game that has bound `output` of the size it is offered, as the mode
    /// that follows the real one.
    pub fn offer_mode(&self, output: &Output, wl_output: &WlOutput) {
        let height =
            wl_output
                .client()
                .and_then(|client| match &client.get_data::<ClientState>()?.kind {
                    ClientKind::Game { instance_id, .. } => {
                        self.games.get(instance_id)?.display_height
                    }
                    ClientKind::Shell | ClientKind::Untrusted => None,
                });
        let Some(mode) = output.current_mode().filter(|_| height.is_some()) else {
            return;
        };
        let transform = output.current_transform();
        let shown = transform.transform_size(mode.size.to_logical(1));
        let offered = transform
            .invert()
            .transform_size(layout::offered(shown, height));
        wl_output.mode(wl_output::Mode::Current, offered.w, offered.h, mode.refresh);
        if wl_output.version() >= wl_output::EVT_DONE_SINCE {
            wl_output.done();
        }
    }

    /// A client drew a new picture of the toplevel surface `root`, if it is one of a game.
    pub fn game_drew(&mut self, root: &WlSurface) {
        if let Some(ClientKind::Game {
            instance_id: id, ..
        }) = self
            .toplevels
            .iter()
            .find(|t| t.surface() == Some(root))
            .map(|t| &t.kind)
            && let Some(game) = self.games.get_mut(id)
        {
            game.drew = true;
        }
    }

    /// An output showed `layers`: counts the new pictures of games among them.
    pub fn count_game_frames(&mut self, layers: &[Layer]) {
        let shown: Vec<String> = self
            .visible_toplevels(layers)
            .filter_map(|toplevel| match &toplevel.kind {
                ClientKind::Game { instance_id, .. } => Some(instance_id.clone()),
                ClientKind::Shell | ClientKind::Untrusted => None,
            })
            .collect();
        for id in shown {
            if let Some(game) = self.games.get_mut(&id)
                && std::mem::take(&mut game.drew)
            {
                game.frames = game.frames.wrapping_add(1);
            }
        }
    }

    /// How many new pictures of the game `instance_id` were shown.
    pub fn game_frames(&self, instance_id: &str) -> u32 {
        self.games.get(instance_id).map_or(0, |game| game.frames)
    }

    /// Instance ids of the games that have mapped a toplevel.
    pub fn mapped_games(&self) -> impl Iterator<Item = &str> {
        self.games
            .iter()
            .filter(|(_, g)| g.mapped)
            .map(|(id, _)| id.as_str())
    }

    pub fn show_home(&mut self) {
        let request = self.stage.show_home(Instant::now());
        self.foreground_requested(request);
    }

    pub fn show_game(&mut self, instance_id: &str) {
        let game = self.games.get(instance_id);
        let request = self.stage.show_game(
            instance_id,
            game.is_some(),
            game.is_some_and(|g| g.mapped),
            Instant::now(),
        );
        self.foreground_requested(request);
    }

    fn foreground_requested(&mut self, request: Request) {
        match request {
            Request::Started => {
                tracing::info!(foreground = ?self.stage.foreground(), "transition started");
                if let Some(previous) = self.transition_timer.take() {
                    self.loop_handle.remove(previous);
                }
                let left = self.stage.transition_left(Instant::now());
                let timer =
                    self.loop_handle
                        .insert_source(Timer::from_duration(left), |_, _, state| {
                            state.hearth.transition_timer = None;
                            state.hearth.finish_transition();
                            TimeoutAction::Drop
                        });
                match timer {
                    Ok(token) => self.transition_timer = Some(token),
                    Err(error) => {
                        tracing::error!(%error, "cannot time a transition; ending it now");
                        self.finish_transition();
                    }
                }
                self.arrange();
            }
            Request::Unchanged if !self.stage.in_transition() => {
                let foreground = self.stage.foreground().clone();
                shell_protocol::send_foreground(self, &foreground);
                self.queue_redraw_all();
            }
            Request::Unchanged | Request::Pending | Request::Ignored => {}
        }
    }

    /// Times the end of the dimming fade that just started, replacing the
    /// timer of the fade it retargets.
    fn start_dim_timer(&mut self) {
        if let Some(previous) = self.dim_timer.take() {
            self.loop_handle.remove(previous);
        }
        let timer =
            self.loop_handle
                .insert_source(Timer::from_duration(DIM_FADE), |_, _, state| {
                    state.hearth.dim_timer = None;
                    state.hearth.end_dim();
                    TimeoutAction::Drop
                });
        match timer {
            Ok(token) => self.dim_timer = Some(token),
            Err(error) => {
                tracing::error!(%error, "cannot time a dimming fade; ending it now");
                self.end_dim();
            }
        }
    }

    /// Ends the dimming fade and draws its last frame.
    fn end_dim(&mut self) {
        self.stage.end_dim();
        tracing::info!(dimmed = self.stage.dim_target() > 0.0, "dimming fade ended");
        self.queue_redraw_all();
    }

    /// Ends the running transition and reports the new foreground. Runs
    /// when the transition's time is up, whether or not an output is
    /// drawing it.
    fn finish_transition(&mut self) {
        if let Some(foreground) = self.stage.finish().cloned() {
            tracing::info!(?foreground, "foreground");
            shell_protocol::send_foreground(self, &foreground);
            self.arrange();
        }
    }

    /// The layout entry of every toplevel at `now`, in mapping order.
    pub fn entries(&self, now: Instant) -> Vec<Entry> {
        self.toplevels
            .iter()
            .map(|t| Entry {
                role: self.role(t),
                mapped: t.mapped,
                opacity: t.opacity(now),
            })
            .collect()
    }

    pub fn role(&self, toplevel: &Toplevel) -> Role {
        let Some(surface) = toplevel.surface() else {
            return Role::Hidden;
        };
        match &toplevel.kind {
            ClientKind::Shell => match shell_protocol::role(surface) {
                Some(ShellRole::Home) => self
                    .output_index(toplevel.requested_output.as_ref())
                    .map_or(Role::StrayHome, |output| Role::Home { output }),
                Some(ShellRole::Overlay) => Role::Overlay,
                Some(ShellRole::Notice) => Role::Notice,
                Some(ShellRole::Keyboard) => Role::Keyboard,
                None => Role::Hidden,
            },
            ClientKind::Game { instance_id, .. } => Role::Game {
                instance_id: instance_id.clone(),
                screen: game_protocol::screen(surface),
            },
            ClientKind::Untrusted => Role::Hidden,
        }
    }

    /// Index of `output` in layout order, the primary output for none; None
    /// for an output that is gone.
    fn output_index(&self, output: Option<&Output>) -> Option<usize> {
        match output {
            Some(output) => self.layout_outputs().position(|o| o == output),
            None => Some(0),
        }
    }

    /// Shows that the toplevel at `index` lost popups.
    pub fn popups_changed(&mut self, index: usize) {
        self.send_surface_outputs(index);
        self.queue_redraw_showing(index);
    }

    /// Puts the surfaces of the toplevel at `index`, where they overlap the
    /// output it is placed on, on that output and no other: its surfaces
    /// leave the other outputs first. Nothing is on an output while the
    /// toplevel is unmapped, not placed, or a shell toplevel with no shell
    /// to show it, and neither is a surface that left the tree.
    fn send_surface_outputs(&mut self, index: usize) {
        let toplevel = &self.toplevels[index];
        let geometry = toplevel.window.geometry();
        let trees = toplevel.trees();
        let surfaces = trees
            .iter()
            .flat_map(|(root, _)| surface_tree(root))
            .collect();
        self.leave_all_outputs(&toplevel.surfaces);
        let shown = toplevel.placement.filter(|_| {
            toplevel.mapped && (toplevel.kind != ClientKind::Shell || self.shell_bound())
        });
        for (position, output) in self.layout_outputs().enumerate() {
            if shown.is_none_or(|p| p.output != position) {
                for (root, _) in &trees {
                    output_update(output, None, root);
                }
            }
        }
        if let Some(placement) = shown
            && let Some(output) = self.layout_outputs().nth(placement.output)
        {
            // The output, in the coordinates of the toplevel's surface.
            let fit = self.fit(index, placement.rect);
            let to_surface = 1.0 / fit.scale;
            let region = Rectangle::new(
                geometry.loc - fit.origin.to_f64().upscale(to_surface).to_i32_round(),
                logical_size(output)
                    .to_f64()
                    .upscale(to_surface)
                    .to_i32_round(),
            );
            for (root, origin) in &trees {
                output_update(
                    output,
                    Some(Rectangle::new(region.loc - *origin, region.size)),
                    root,
                );
            }
        }
        self.toplevels[index].surfaces = surfaces;
    }

    /// Has those of `surfaces` that are in no toplevel's tree any more leave
    /// their output.
    fn leave_all_outputs(&self, surfaces: &[WlSurface]) {
        for surface in surfaces.iter().filter(|s| !self.is_in_a_toplevel(s)) {
            self.layout_outputs().for_each(|o| o.leave(surface));
        }
    }

    /// Whether `surface` is in the tree of some toplevel or of its popups.
    fn is_in_a_toplevel(&self, surface: &WlSurface) -> bool {
        let toplevel = self.toplevel_surface(surface);
        self.toplevels
            .iter()
            .any(|t| t.surface() == Some(&toplevel))
    }

    /// Drops the surfaces that are gone from the outputs' record of the
    /// surfaces on them, which only a leave or this removes.
    pub fn forget_dead_surfaces(&self) {
        for output in self.layout_outputs() {
            output.cleanup();
        }
    }

    /// Ends the presence of every surface on `output`, which is going away.
    pub fn leave_output(&self, output: &Output) {
        for surface in self.toplevels.iter().flat_map(|t| &t.surfaces) {
            output.leave(surface);
        }
    }

    pub fn output_sizes(&self) -> Vec<Size<i32, Logical>> {
        self.layout_outputs().map(logical_size).collect()
    }

    /// The layers `output` shows at `now`, bottom to top.
    pub fn output_layers(&self, output: &Output, now: Instant) -> Vec<Layer> {
        let Some(index) = self.layout_outputs().position(|o| o == output) else {
            return Vec::new();
        };
        let mut layers = layout::arrange(
            &self.output_sizes(),
            &self.entries(now),
            &self.retained_entries(),
            &self.stage,
            self.shell_bound(),
            now,
        );
        if index >= layers.len() {
            return Vec::new();
        }
        let mut layers = layers.swap_remove(index);
        if index == 0 {
            self.add_cursor(&mut layers);
        }
        layers
    }

    /// Puts the picture of the pointer just above the windows of the program
    /// in front.
    fn add_cursor(&self, layers: &mut Vec<Layer>) {
        let Some(cursor) = self.cursor() else {
            return;
        };
        let program = layers.iter().rposition(|layer| match layer {
            Layer::Window { window, .. } => self.toplevels[*window].kind != ClientKind::Shell,
            Layer::Retained { .. } | Layer::Dim { .. } | Layer::Cursor(_) => false,
        });
        if let Some(program) = program {
            layers.insert(program + 1, Layer::Cursor(cursor));
        }
    }

    /// Whether the program in front, if any, has a pointer.
    fn foreground_has_pointer(&self) -> bool {
        match self.stage.foreground() {
            Foreground::Game(instance_id) => self
                .games
                .get(instance_id)
                .is_some_and(|game| game.program == Program::WithPointer),
            Foreground::Home => false,
        }
    }

    /// Applies the current roles, outputs and foreground: places every
    /// toplevel, configures it, and moves keyboard and controller focus.
    pub fn arrange(&mut self) {
        self.end_replaced_retained_frames();
        let sizes = self.output_sizes();
        let now = Instant::now();
        let entries = self.entries(now);
        let foreground = self.stage.foreground().clone();
        let withheld = self.withholds_input();
        let focus = self
            .focus_target(&entries, &foreground)
            .filter(|_| !withheld);

        for (toplevel, entry) in self.toplevels.iter_mut().zip(&entries) {
            let dual = match &entry.role {
                Role::Game { instance_id, .. } => layout::is_dual_screen(&entries, instance_id),
                _ => false,
            };
            toplevel.placement = layout::place(&entry.role, &sizes, dual);
        }

        for (index, toplevel) in self.toplevels.iter().enumerate() {
            let size = toplevel.placement.map(|p| p.rect.size).or_else(|| {
                let output = self.output_index(toplevel.requested_output.as_ref());
                sizes.get(output.unwrap_or(0)).copied()
            });
            // A game is suspended once it has shown a frame and while it is
            // not the foreground; before its first frame it must keep
            // running to produce one.
            let suspended = matches!(
                &toplevel.kind,
                ClientKind::Game { instance_id: id, .. } if foreground != Foreground::Game(id.clone())
                    && self.games.get(id).is_some_and(|g| g.mapped)
            );
            let configure_due = toplevel.configure_due.take();
            if let Some(surface) = toplevel.window.toplevel() {
                surface.with_pending_state(|state| {
                    if toplevel.is_windowed_game() {
                        state.size = None;
                        state.states.unset(xdg_toplevel::State::Fullscreen);
                    } else {
                        state.size = match &toplevel.kind {
                            ClientKind::Game {
                                instance_id: id, ..
                            } => {
                                let height = self.games.get(id).and_then(|g| g.display_height);
                                size.map(|size| layout::offered(size, height))
                            }
                            ClientKind::Shell | ClientKind::Untrusted => size,
                        };
                        state.states.set(xdg_toplevel::State::Fullscreen);
                    }
                    if focus == Some(index) {
                        state.states.set(xdg_toplevel::State::Activated);
                    } else {
                        state.states.unset(xdg_toplevel::State::Activated);
                    }
                    if suspended {
                        state.states.set(xdg_toplevel::State::Suspended);
                    } else {
                        state.states.unset(xdg_toplevel::State::Suspended);
                    }
                });
                let configured = surface.is_initial_configure_sent();
                if configured && configure_due {
                    surface.send_configure();
                } else if configured {
                    surface.send_pending_configure();
                }
            }
        }
        for index in 0..self.toplevels.len() {
            self.send_surface_outputs(index);
        }

        let overlay = entries
            .iter()
            .rposition(|e| e.mapped && e.role == Role::Overlay)
            .filter(|_| self.shell_bound())
            .and_then(|index| self.toplevels[index].surface());
        let overlay_mapped = overlay.is_some();
        let dim = overlay.map_or(0.0, shell_protocol::overlay_dim);
        if self.stage.set_dim(dim, now) {
            self.start_dim_timer();
        }

        self.keyboard_focus = focus
            .and_then(|i| self.toplevels.get(i))
            .and_then(|t| t.surface().cloned());

        let keyboard_shown =
            layout::shown_keyboard(&entries, &foreground, self.shell_bound()).is_some();
        let controller_focus =
            if overlay_mapped || keyboard_shown || foreground == Foreground::Home || withheld {
                ControllerFocus::Shell
            } else if self.foreground_has_pointer() {
                ControllerFocus::Pointer
            } else {
                ControllerFocus::Game
            };
        if self.controller_focus != controller_focus {
            self.controller_focus = controller_focus;
            self.inputplumber.set_focus(controller_focus);
            if controller_focus != ControllerFocus::Shell {
                self.release_shell_actions();
            }
        }
        self.queue_redraw_all();
    }

    /// The toplevel with keyboard focus: the topmost overlay while one is
    /// mapped, else the foreground's toplevel on the primary output.
    fn focus_target(&self, entries: &[Entry], foreground: &Foreground) -> Option<usize> {
        let shell_bound = self.shell_bound();
        let topmost = |matches: &dyn Fn(&Role) -> bool| {
            entries.iter().rposition(|e| e.mapped && matches(&e.role))
        };
        if shell_bound && let Some(overlay) = topmost(&|r| *r == Role::Overlay) {
            return Some(overlay);
        }
        match foreground {
            Foreground::Home if shell_bound => {
                let home = layout::home_role(entries, 0);
                topmost(&|r| *r == home)
            }
            Foreground::Home => None,
            Foreground::Game(instance_id) => topmost(
                &|r| matches!(r, Role::Game { instance_id: id, screen: 0 } if id == instance_id),
            ),
        }
    }

    /// Whether the program in front, and an overlay over it, get no input, since
    /// the picture is dimmed or off: the press that brings it back does nothing
    /// else.
    pub fn withholds_input(&self) -> bool {
        matches!(self.stage.foreground(), Foreground::Game(_)) && self.is_primary_dimmed()
    }

    /// The toplevel that takes the touches at `position` of `output`.
    pub fn touch_target(&self, output: &Output, position: Point<f64, Logical>) -> Option<usize> {
        if self.withholds_input() {
            return None;
        }
        layout::touch_target(
            self.layout_outputs().position(|o| o == output)?,
            &self.output_sizes(),
            &self.entries(Instant::now()),
            self.stage.foreground(),
            self.shell_bound(),
            |index, place| self.covers(index, place, position),
        )
    }

    /// The controller focus last applied.
    pub fn shell_has_controller_focus(&self) -> bool {
        self.controller_focus == ControllerFocus::Shell
    }

    /// Forwards a controller action or system key to the shell, if there is
    /// one: the next shell is not told the release of an action pressed
    /// before it. Action presses reach it only while it has focus, except
    /// Guide and Quick, which always do; a release reaches it only after its
    /// press did. Controllers holding the same action count as one: the shell
    /// sees the first press and the last release. `source` is the controller
    /// the input comes from, when it comes from one: before an input that
    /// reaches it, the shell is told of that controller's labels, of the
    /// button that confirms on it, and of the controller itself, each if it is
    /// not the one before.
    pub fn shell_input(&mut self, input: ShellInput, source: Option<InputSource>) {
        if !self.shell_bound() {
            return;
        }
        let forward = match input {
            ShellInput::Action {
                action,
                pressed: true,
                ..
            } => {
                if action.reaches_shell_in_every_state() || self.shell_has_controller_focus() {
                    let holders = self.shell_pressed.entry(action).or_insert(0);
                    *holders += 1;
                    *holders == 1
                } else {
                    false
                }
            }
            ShellInput::Action {
                action,
                pressed: false,
                ..
            } => match self.shell_pressed.get_mut(&action) {
                Some(1) => {
                    self.shell_pressed.remove(&action);
                    true
                }
                Some(holders) => {
                    *holders -= 1;
                    false
                }
                None => false,
            },
            ShellInput::SystemKey { .. } => true,
        };
        if !forward {
            return;
        }
        let mut controller = None;
        if let Some(source) = source {
            self.set_button_labels(source.labels);
            controller = self.controller_used(&source.device);
        }
        shell_protocol::send_input(self, input, controller);
    }

    /// The hints are now for a controller with `labels`.
    pub fn set_button_labels(&mut self, labels: ButtonLabels) {
        if labels == self.button_labels {
            return;
        }
        let confirm = self.confirm_place();
        self.button_labels = labels;
        self.send_confirm_place_after(confirm);
        shell_protocol::send_button_labels(self);
    }

    /// The button that confirms on the controller the hints are for.
    pub fn confirm_place(&self) -> ConfirmPlace {
        self.confirm.place(self.button_labels)
    }

    pub fn set_confirm(&mut self, choice: ConfirmChoice) {
        let before = self.confirm_place();
        self.confirm = choice;
        self.inputplumber.set_confirm(choice);
        self.send_confirm_place_after(before);
    }

    /// Tells the shell which button confirms, unless it is still the one at
    /// `before`.
    fn send_confirm_place_after(&self, before: ConfirmPlace) {
        if self.confirm_place() != before {
            shell_protocol::send_confirm_button(self);
        }
    }

    /// Releases every action the shell holds pressed, as focus leaves it. A
    /// release reported later is dropped.
    fn release_shell_actions(&mut self) {
        let time_ms = monotonic_ms();
        let pressed: Vec<UiAction> = self
            .shell_pressed
            .drain()
            .map(|(action, _)| action)
            .collect();
        for action in pressed {
            shell_protocol::send_input(
                self,
                ShellInput::Action {
                    action,
                    pressed: false,
                    time_ms,
                },
                None,
            );
        }
    }

    /// The toplevels `layers` show.
    pub fn visible_toplevels<'a>(
        &'a self,
        layers: &'a [Layer],
    ) -> impl Iterator<Item = &'a Toplevel> {
        layers.iter().filter_map(|layer| match layer {
            Layer::Window { window, alpha, .. } if *alpha > 0.0 => self.toplevels.get(*window),
            Layer::Window { .. }
            | Layer::Retained { .. }
            | Layer::Dim { .. }
            | Layer::Cursor(_) => None,
        })
    }

    /// Redraws the outputs that show toplevel `index`.
    fn queue_redraw_showing(&mut self, index: usize) {
        let now = Instant::now();
        let outputs: Vec<Output> = self.layout_outputs().cloned().collect();
        let layers = layout::arrange(
            &self.output_sizes(),
            &self.entries(now),
            &self.retained_entries(),
            &self.stage,
            self.shell_bound(),
            now,
        );
        for (output, layers) in outputs.iter().zip(layers) {
            let shown = layers
                .iter()
                .any(|layer| matches!(layer, Layer::Window { window, .. } if *window == index));
            if shown {
                self.queue_redraw(output);
            }
        }
    }
}

/// The surfaces of the tree of `root`, itself included.
fn surface_tree(root: &WlSurface) -> Vec<WlSurface> {
    let mut surfaces = Vec::new();
    with_surface_tree_downward(
        root,
        (),
        |_, _, ()| TraversalAction::DoChildren(()),
        |surface, _, ()| surfaces.push(surface.clone()),
        |_, _, ()| true,
    );
    surfaces
}
