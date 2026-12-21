//! Toplevels, games and focus: applies the layout to clients.
//!
//! Who a toplevel belongs to comes from its client's security context: a
//! client outside any context is the shell; a client in a context with
//! sandbox engine `org.hearth` and an instance id is that game; any other
//! client is never shown.

use std::time::Instant;

use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Size};
use smithay::wayland::security_context::SecurityContext;
use smithay::wayland::shell::xdg::ToplevelSurface;

use crate::game_protocol;
use crate::input::{ButtonLabels, ControllerFocus, ShellInput, UiAction, monotonic_ms};
use crate::layout::{self, Entry, Layer, Role};
use crate::retained::ToplevelId;
use crate::shell_protocol::{self, ShellRole};
use crate::stage::{Foreground, Request, TRANSITION};
use crate::state::{Hearth, logical_size};

/// Sandbox engine of the security contexts the shell creates for games.
pub const GAME_SANDBOX_ENGINE: &str = "org.hearth";

/// Who a client is, from its security context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientKind {
    Shell,
    Game(String),
    Untrusted,
}

impl ClientKind {
    pub fn from_security_context(context: Option<&SecurityContext>) -> ClientKind {
        let Some(context) = context else {
            return ClientKind::Shell;
        };
        match (&context.sandbox_engine, &context.instance_id) {
            (Some(engine), Some(instance_id))
                if engine == GAME_SANDBOX_ENGINE && !instance_id.is_empty() =>
            {
                ClientKind::Game(instance_id.clone())
            }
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
    /// The output asked for with `xdg_toplevel.set_fullscreen`.
    pub requested_output: Option<Output>,
    pub mapped: bool,
    /// Where the toplevel was last mapped in the sequence of all mappings;
    /// 0 for one that never was.
    pub mapping: u64,
}

impl Toplevel {
    pub fn surface(&self) -> Option<&WlSurface> {
        self.window.toplevel().map(ToplevelSurface::wl_surface)
    }

    /// Whether the client of the toplevel is still connected.
    pub fn client_connected(&self) -> bool {
        self.surface().is_some_and(|s| s.client().is_some())
    }
}

/// A connected game, by instance id.
#[derive(Debug, Default)]
pub struct Game {
    connections: usize,
    mapped: bool,
}

impl Hearth {
    pub fn add_toplevel(&mut self, surface: ToplevelSurface, kind: ClientKind) {
        let id = self.next_toplevel_id();
        self.toplevels.push(Toplevel {
            id,
            window: Window::new_wayland_window(surface),
            kind,
            requested_output: None,
            mapped: false,
            mapping: 0,
        });
        self.arrange();
    }

    pub fn remove_toplevel(&mut self, surface: &ToplevelSurface) {
        let before = self.toplevels.len();
        self.toplevels
            .retain(|t| t.window.toplevel() != Some(surface));
        if self.toplevels.len() != before {
            self.arrange();
        }
    }

    pub fn request_fullscreen_output(&mut self, surface: &ToplevelSurface, output: Option<Output>) {
        if let Some(toplevel) = self
            .toplevels
            .iter_mut()
            .find(|t| t.window.toplevel() == Some(surface))
        {
            toplevel.requested_output = output;
            self.arrange();
        }
    }

    /// Follows a commit on the root surface of a toplevel: sends its
    /// initial configure, and notices when it gains or loses its buffer.
    pub fn toplevel_committed(&mut self, root: &WlSurface) {
        let Some(index) = self
            .toplevels
            .iter()
            .position(|t| t.surface() == Some(root))
        else {
            return;
        };
        let toplevel = &mut self.toplevels[index];
        toplevel.window.on_commit();
        if let Some(surface) = toplevel.window.toplevel()
            && !surface.is_initial_configure_sent()
        {
            self.arrange();
            if let Some(surface) = self.toplevels[index].window.toplevel() {
                surface.send_configure();
            }
            return;
        }

        let mapped = with_renderer_surface_state(root, |s| s.buffer().is_some()).unwrap_or(false);
        if self.toplevels[index].mapped == mapped {
            self.queue_redraw_showing(index);
            return;
        }
        self.toplevels[index].mapped = mapped;
        if mapped {
            let kind = self.toplevels[index].kind.clone();
            self.raise_mapped(index);
            if let ClientKind::Game(instance_id) = kind {
                self.game_toplevel_mapped(&instance_id);
            }
        }
        self.arrange();
    }

    /// Puts the toplevel at `index`, which has just been mapped, above the
    /// toplevels mapped before it.
    fn raise_mapped(&mut self, index: usize) {
        let mapping = self.next_mapping();
        let mut toplevel = self.toplevels.remove(index);
        toplevel.mapping = mapping;
        self.toplevels.push(toplevel);
    }

    pub fn game_connected(&mut self, instance_id: &str) {
        self.games
            .entry(instance_id.to_owned())
            .or_default()
            .connections += 1;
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
        tracing::info!(instance_id, "game gone");
        shell_protocol::send_game_gone(self, instance_id);
        let request = self.stage.game_gone(instance_id, Instant::now());
        self.foreground_requested(request);
    }

    fn game_toplevel_mapped(&mut self, instance_id: &str) {
        let game = self.games.entry(instance_id.to_owned()).or_default();
        if game.mapped {
            return;
        }
        game.mapped = true;
        tracing::info!(instance_id, "game mapped");
        shell_protocol::send_game_mapped(self, instance_id);
        let request = self.stage.game_mapped(instance_id, Instant::now());
        self.foreground_requested(request);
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
                let timer = self.loop_handle.insert_source(
                    Timer::from_duration(TRANSITION),
                    |_, _, state| {
                        state.hearth.transition_timer = None;
                        state.hearth.finish_transition();
                        TimeoutAction::Drop
                    },
                );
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

    /// The layout entry of every toplevel, in mapping order.
    fn entries(&self) -> Vec<Entry> {
        self.toplevels
            .iter()
            .map(|t| Entry {
                role: self.role(t),
                mapped: t.mapped,
            })
            .collect()
    }

    pub fn role(&self, toplevel: &Toplevel) -> Role {
        let Some(surface) = toplevel.surface() else {
            return Role::Hidden;
        };
        match &toplevel.kind {
            ClientKind::Shell => match shell_protocol::role(surface) {
                Some(ShellRole::Home) => Role::Home {
                    output: self.output_index(toplevel.requested_output.as_ref()),
                },
                Some(ShellRole::Overlay) => Role::Overlay,
                Some(ShellRole::Notice) => Role::Notice,
                None => Role::Hidden,
            },
            ClientKind::Game(instance_id) => Role::Game {
                instance_id: instance_id.clone(),
                screen: game_protocol::screen(surface),
            },
            ClientKind::Untrusted => Role::Hidden,
        }
    }

    /// Index of `output` in layout order; the primary output for none or
    /// for an output that is gone.
    fn output_index(&self, output: Option<&Output>) -> usize {
        output
            .and_then(|o| self.layout_outputs().position(|candidate| candidate == o))
            .unwrap_or(0)
    }

    pub fn output_sizes(&self) -> Vec<Size<i32, Logical>> {
        self.layout_outputs().map(logical_size).collect()
    }

    /// The layers `output` shows now, bottom to top.
    pub fn output_layers(&self, output: &Output) -> Vec<Layer> {
        let Some(index) = self.layout_outputs().position(|o| o == output) else {
            return Vec::new();
        };
        let mut layers = layout::arrange(
            &self.output_sizes(),
            &self.entries(),
            &self.retained_entries(),
            &self.stage,
            self.shell_bound(),
            Instant::now(),
        );
        if index < layers.len() {
            layers.swap_remove(index)
        } else {
            Vec::new()
        }
    }

    /// Applies the current roles, outputs and foreground: places every
    /// toplevel, configures it, and moves keyboard and controller focus.
    pub fn arrange(&mut self) {
        self.end_replaced_retained_frames();
        let outputs: Vec<Output> = self.layout_outputs().cloned().collect();
        let sizes = self.output_sizes();
        let entries = self.entries();
        let foreground = self.stage.foreground().clone();
        let focus = self.focus_target(&entries, &foreground);

        for (index, (toplevel, entry)) in self.toplevels.iter().zip(&entries).enumerate() {
            let dual = match &entry.role {
                Role::Game { instance_id, .. } => layout::is_dual_screen(&entries, instance_id),
                _ => false,
            };
            let placement = layout::place(&entry.role, &sizes, dual);
            let size = placement.map(|p| p.rect.size).or_else(|| {
                sizes
                    .get(self.output_index(toplevel.requested_output.as_ref()))
                    .copied()
            });
            // A game is suspended once it has shown a frame and while it is
            // not the foreground; before its first frame it must keep
            // running to produce one.
            let suspended = matches!(
                &toplevel.kind,
                ClientKind::Game(id) if foreground != Foreground::Game(id.clone())
                    && self.games.get(id).is_some_and(|g| g.mapped)
            );
            if let Some(surface) = toplevel.window.toplevel() {
                surface.with_pending_state(|state| {
                    state.size = size;
                    state.states.set(xdg_toplevel::State::Fullscreen);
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
                if surface.is_initial_configure_sent() {
                    surface.send_pending_configure();
                }
            }
            match placement.and_then(|p| outputs.get(p.output).map(|o| (o, p))) {
                Some((output, placement)) if toplevel.mapped => {
                    let origin = output.current_location();
                    let location: Point<i32, Logical> = origin + placement.rect.loc;
                    self.space
                        .map_element(toplevel.window.clone(), location, false);
                }
                _ => self.space.unmap_elem(&toplevel.window),
            }
        }
        self.space.refresh();

        let overlay_mapped =
            self.shell_bound() && entries.iter().any(|e| e.mapped && e.role == Role::Overlay);
        self.stage
            .set_overlay_mapped(overlay_mapped, Instant::now());

        self.keyboard_focus = focus
            .and_then(|i| self.toplevels.get(i))
            .and_then(|t| t.surface().cloned());

        let controller_focus = if overlay_mapped || foreground == Foreground::Home {
            ControllerFocus::Shell
        } else {
            ControllerFocus::Game
        };
        if self.controller_focus != controller_focus {
            self.controller_focus = controller_focus;
            self.inputplumber.set_focus(controller_focus);
            if controller_focus == ControllerFocus::Game {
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
            Foreground::Home if shell_bound => topmost(&|r| *r == Role::Home { output: 0 }),
            Foreground::Home => None,
            Foreground::Game(instance_id) => topmost(
                &|r| matches!(r, Role::Game { instance_id: id, screen: 0 } if id == instance_id),
            ),
        }
    }

    /// The controller focus last applied.
    pub fn shell_has_controller_focus(&self) -> bool {
        self.controller_focus == ControllerFocus::Shell
    }

    /// Forwards a controller action or system key to the shell. Action
    /// presses reach it only while it has focus, except Guide and Quick,
    /// which always do; a release reaches it only after its press did.
    /// Controllers holding the same action count as one: the shell sees the
    /// first press and the last release. `labels` are those of the
    /// controller the input comes from, when it comes from one; the shell
    /// is told of them before an input that reaches it.
    pub fn shell_input(&mut self, input: ShellInput, labels: Option<ButtonLabels>) {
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
        if let Some(labels) = labels_to_send(self.button_labels, labels) {
            self.button_labels = labels;
            shell_protocol::send_button_labels(self);
        }
        shell_protocol::send_input(self, input);
    }

    /// Releases every action the shell holds pressed, as focus leaves it:
    /// their real releases go to the game.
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
            );
        }
    }

    /// The toplevels `layers` show.
    pub fn visible_windows<'a>(&'a self, layers: &'a [Layer]) -> impl Iterator<Item = &'a Window> {
        layers.iter().filter_map(|layer| match layer {
            Layer::Window { window, alpha, .. } if *alpha > 0.0 => {
                self.toplevels.get(*window).map(|t| &t.window)
            }
            Layer::Window { .. } | Layer::Retained { .. } | Layer::Dim { .. } => None,
        })
    }

    /// Redraws the outputs that show toplevel `index`.
    fn queue_redraw_showing(&mut self, index: usize) {
        let outputs: Vec<Output> = self.layout_outputs().cloned().collect();
        let layers = layout::arrange(
            &self.output_sizes(),
            &self.entries(),
            &self.retained_entries(),
            &self.stage,
            self.shell_bound(),
            Instant::now(),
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

/// The labels to tell the shell of before an input it receives: those of
/// the input's controller, when they are known and not what the shell was
/// told last.
fn labels_to_send(current: ButtonLabels, incoming: Option<ButtonLabels>) -> Option<ButtonLabels> {
    incoming.filter(|&labels| labels != current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_labels_are_sent() {
        assert_eq!(
            labels_to_send(ButtonLabels::Position, Some(ButtonLabels::Xbox)),
            Some(ButtonLabels::Xbox)
        );
        assert_eq!(
            labels_to_send(ButtonLabels::Nintendo, Some(ButtonLabels::Position)),
            Some(ButtonLabels::Position)
        );
    }

    #[test]
    fn the_same_labels_are_not_sent_again() {
        assert_eq!(
            labels_to_send(ButtonLabels::PlayStation, Some(ButtonLabels::PlayStation)),
            None
        );
    }

    #[test]
    fn inputs_of_no_controller_keep_the_labels() {
        assert_eq!(labels_to_send(ButtonLabels::Xbox, None), None);
    }
}
