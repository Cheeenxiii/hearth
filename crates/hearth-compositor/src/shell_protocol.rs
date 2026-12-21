//! `hearth_shell_v1`: roles, foreground control and input for the shell.

use std::cell::Cell;
use std::time::Duration;

use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};
use smithay::wayland::compositor::with_states;

use crate::input::controllers::ControllerId;
use crate::input::{ButtonLabels, ShellInput, SystemKey, UiAction};
use crate::protocols::hearth_shell::hearth_shell_v1::{self, HearthShellV1};
use crate::stage::Foreground;
use crate::state::{ClientState, Hearth, State};
use crate::windows::ClientKind;

const VERSION: u32 = 1;

/// The role the shell gave a surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellRole {
    Home,
    Overlay,
    Notice,
}

/// Per-surface storage of the role; it lasts as long as the surface.
#[derive(Debug, Default)]
struct RoleCell(Cell<Option<ShellRole>>);

/// The role of `surface`, if the shell gave it one.
pub fn role(surface: &WlSurface) -> Option<ShellRole> {
    with_states(surface, |states| {
        states
            .data_map
            .get::<RoleCell>()
            .and_then(|cell| cell.0.get())
    })
}

/// Global data: the global is visible to clients outside any security
/// context only.
pub struct ShellGlobal;

pub fn create_global(display: &DisplayHandle) {
    display.create_global::<State, HearthShellV1, ShellGlobal>(VERSION, ShellGlobal);
}

impl GlobalDispatch<HearthShellV1, ShellGlobal> for State {
    fn bind(
        state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<HearthShellV1>,
        _global_data: &ShellGlobal,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let shell = data_init.init(resource, ());
        if state.hearth.shell.is_some() {
            shell.post_error(
                hearth_shell_v1::Error::AlreadyBound,
                "another hearth_shell_v1 object exists",
            );
            return;
        }
        tracing::info!("shell bound");
        state.hearth.shell = Some(shell.clone());
        if let Some(primary) = state.hearth.primary_output() {
            send_primary_output_to(&shell, primary);
        }
        shell.button_labels(protocol_labels(state.hearth.button_labels));
        state.hearth.bind_controllers(&shell);
        for (output, level) in state.hearth.unsettled_levels() {
            send_output_level_to(&shell, output, level);
        }
        for output in state.hearth.retained_outputs() {
            send_retained_frame_to(&shell, output);
        }
        let games: Vec<String> = state.hearth.mapped_games().map(str::to_owned).collect();
        for instance_id in games {
            shell.game_mapped(instance_id);
        }
        shell.foreground(state.hearth.stage.foreground().instance_id().to_owned());
        state.hearth.arrange();
    }

    fn can_view(client: Client, _global_data: &ShellGlobal) -> bool {
        client
            .get_data::<ClientState>()
            .is_some_and(|data| data.kind == ClientKind::Shell)
    }
}

impl Dispatch<HearthShellV1, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        shell: &HearthShellV1,
        request: hearth_shell_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            hearth_shell_v1::Request::Destroy => {}
            hearth_shell_v1::Request::SetRole { surface, role } => {
                let role = match role {
                    WEnum::Value(hearth_shell_v1::Role::Home) => ShellRole::Home,
                    WEnum::Value(hearth_shell_v1::Role::Overlay) => ShellRole::Overlay,
                    WEnum::Value(hearth_shell_v1::Role::Notice) => ShellRole::Notice,
                    WEnum::Unknown(_) => {
                        shell.post_error(hearth_shell_v1::Error::Role, "unknown role");
                        return;
                    }
                };
                set_role(state, shell, &surface, role);
            }
            hearth_shell_v1::Request::ShowHome => state.hearth.show_home(),
            hearth_shell_v1::Request::ShowGame { instance_id } => {
                state.hearth.show_game(&instance_id)
            }
            hearth_shell_v1::Request::SetPrimaryOutput { output } => {
                let output = output.as_ref().and_then(Output::from_resource);
                state.hearth.choose_primary_output(output);
            }
            hearth_shell_v1::Request::SetOutputLevel {
                output,
                level,
                duration,
            } => {
                if let Some(output) = Output::from_resource(&output) {
                    tracing::info!(
                        output = output.name(),
                        level,
                        duration,
                        "output level requested"
                    );
                    state.set_output_level(
                        &output,
                        level as f32,
                        Duration::from_millis(u64::from(duration)),
                    );
                }
            }
            hearth_shell_v1::Request::SetPlayerOrder { controllers } => {
                let (chunks, remainder) = controllers.as_chunks::<{ size_of::<ControllerId>() }>();
                if !remainder.is_empty() {
                    shell.post_error(
                        hearth_shell_v1::Error::PlayerOrder,
                        "the array is not a list of 32-bit ids",
                    );
                    return;
                }
                let ids: Vec<ControllerId> = chunks
                    .iter()
                    .copied()
                    .map(ControllerId::from_ne_bytes)
                    .collect();
                state.hearth.set_player_order(&ids);
            }
        }
    }

    fn destroyed(
        state: &mut Self,
        _client: smithay::reexports::wayland_server::backend::ClientId,
        shell: &HearthShellV1,
        _data: &(),
    ) {
        if state.hearth.shell.as_ref() == Some(shell) {
            tracing::info!("shell gone");
            state.hearth.shell = None;
            state.hearth.shell_pressed.clear();
            state.hearth.controller_objects.clear();
            state.hearth.end_input(true);
            state.restore_output_levels();
            state.hearth.arrange();
        }
    }
}

fn set_role(state: &mut State, shell: &HearthShellV1, surface: &WlSurface, role: ShellRole) {
    let has_buffer =
        with_renderer_surface_state(surface, |s| s.buffer().is_some()).unwrap_or(false);
    let accepted = with_states(surface, |states| {
        let cell = states.data_map.get_or_insert(RoleCell::default);
        if cell.0.get().is_some() || has_buffer {
            false
        } else {
            cell.0.set(Some(role));
            true
        }
    });
    if accepted {
        state.hearth.arrange();
    } else {
        shell.post_error(
            hearth_shell_v1::Error::Role,
            "the surface already has a shell role, or has already attached a buffer",
        );
    }
}

impl Hearth {
    /// Whether a `hearth_shell_v1` object exists.
    pub fn shell_bound(&self) -> bool {
        self.shell.is_some()
    }
}

pub fn send_foreground(hearth: &Hearth, foreground: &Foreground) {
    if let Some(shell) = &hearth.shell {
        shell.foreground(foreground.instance_id().to_owned());
    }
}

pub fn send_game_mapped(hearth: &Hearth, instance_id: &str) {
    if let Some(shell) = &hearth.shell {
        shell.game_mapped(instance_id.to_owned());
    }
}

pub fn send_game_gone(hearth: &Hearth, instance_id: &str) {
    if let Some(shell) = &hearth.shell {
        shell.game_gone(instance_id.to_owned());
    }
}

/// Sends `primary_output` with every `wl_output` the shell bound for it.
pub fn send_primary_output(hearth: &Hearth) {
    if let (Some(shell), Some(primary)) = (&hearth.shell, hearth.primary_output()) {
        send_primary_output_to(shell, primary);
    }
}

/// Sends what the shell is told of an output on bind, for a `wl_output` it
/// has just bound: `primary_output`, `output_level` and `retained_frame`,
/// each when it applies to the output.
pub fn output_bound(hearth: &Hearth, output: &Output, wl_output: &WlOutput) {
    let Some(shell) = &hearth.shell else {
        return;
    };
    if !shell.id().same_client_as(&wl_output.id()) {
        return;
    }
    if hearth.primary_output() == Some(output) {
        shell.primary_output(wl_output);
    }
    if let Some(level) = hearth.unsettled_level(output) {
        shell.output_level(wl_output, f64::from(level));
    }
    if hearth.holds_retained_frame(output) {
        shell.retained_frame(wl_output);
    }
}

/// Sends `output_level` with every `wl_output` the shell bound for
/// `output`.
pub fn send_output_level(hearth: &Hearth, output: &Output, level: f32) {
    if let Some(shell) = &hearth.shell {
        send_output_level_to(shell, output, level);
    }
}

fn send_output_level_to(shell: &HearthShellV1, output: &Output, level: f32) {
    let Some(client) = shell.client() else {
        return;
    };
    for wl_output in output.client_outputs(&client) {
        shell.output_level(&wl_output, f64::from(level));
    }
}

fn send_retained_frame_to(shell: &HearthShellV1, output: &Output) {
    let Some(client) = shell.client() else {
        return;
    };
    for wl_output in output.client_outputs(&client) {
        shell.retained_frame(&wl_output);
    }
}

pub fn send_button_labels(hearth: &Hearth) {
    if let Some(shell) = &hearth.shell {
        shell.button_labels(protocol_labels(hearth.button_labels));
    }
}

fn send_primary_output_to(shell: &HearthShellV1, primary: &Output) {
    let Some(client) = shell.client() else {
        return;
    };
    for wl_output in primary.client_outputs(&client) {
        shell.primary_output(&wl_output);
    }
}

pub fn send_input(hearth: &Hearth, input: ShellInput) {
    let Some(shell) = &hearth.shell else {
        return;
    };
    let state = |pressed: bool| {
        if pressed {
            hearth_shell_v1::State::Pressed
        } else {
            hearth_shell_v1::State::Released
        }
    };
    match input {
        ShellInput::Action {
            action,
            pressed,
            time_ms,
        } => shell.action(protocol_action(action), state(pressed), time_ms),
        ShellInput::SystemKey {
            key,
            pressed,
            time_ms,
        } => {
            let key = match key {
                SystemKey::VolumeUp => hearth_shell_v1::SystemKey::VolumeUp,
                SystemKey::VolumeDown => hearth_shell_v1::SystemKey::VolumeDown,
                SystemKey::Power => hearth_shell_v1::SystemKey::Power,
                SystemKey::Mute => hearth_shell_v1::SystemKey::Mute,
                SystemKey::BrightnessUp => hearth_shell_v1::SystemKey::BrightnessUp,
                SystemKey::BrightnessDown => hearth_shell_v1::SystemKey::BrightnessDown,
            };
            shell.system_key(key, state(pressed), time_ms);
        }
    }
}

fn protocol_action(action: UiAction) -> hearth_shell_v1::Action {
    match action {
        UiAction::Accept => hearth_shell_v1::Action::Accept,
        UiAction::Back => hearth_shell_v1::Action::Back,
        UiAction::Context => hearth_shell_v1::Action::Context,
        UiAction::Action => hearth_shell_v1::Action::Action,
        UiAction::Option => hearth_shell_v1::Action::Option,
        UiAction::Select => hearth_shell_v1::Action::Select,
        UiAction::Up => hearth_shell_v1::Action::Up,
        UiAction::Down => hearth_shell_v1::Action::Down,
        UiAction::Left => hearth_shell_v1::Action::Left,
        UiAction::Right => hearth_shell_v1::Action::Right,
        UiAction::L1 => hearth_shell_v1::Action::L1,
        UiAction::R1 => hearth_shell_v1::Action::R1,
        UiAction::L2 => hearth_shell_v1::Action::L2,
        UiAction::R2 => hearth_shell_v1::Action::R2,
        UiAction::Guide => hearth_shell_v1::Action::Guide,
        UiAction::Quick => hearth_shell_v1::Action::Quick,
    }
}

fn protocol_labels(labels: ButtonLabels) -> hearth_shell_v1::ButtonLabels {
    match labels {
        ButtonLabels::Position => hearth_shell_v1::ButtonLabels::Position,
        ButtonLabels::Xbox => hearth_shell_v1::ButtonLabels::Xbox,
        ButtonLabels::PlayStation => hearth_shell_v1::ButtonLabels::Playstation,
        ButtonLabels::Nintendo => hearth_shell_v1::ButtonLabels::Nintendo,
    }
}
