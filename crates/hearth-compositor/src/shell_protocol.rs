//! `hearth_shell_v1`: roles, foreground control and input for the shell.

use std::cell::Cell;
use std::time::Duration;

use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::output::Output;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};
use smithay::wayland::compositor::with_states;

use crate::displays::DisplayId;
use crate::input::buttons::GameButtons;
use crate::input::controllers::ControllerId;
use crate::input::{ButtonLabels, ConfirmChoice, ConfirmPlace, ShellInput, SystemKey, UiAction};
use crate::protocols::hearth_shell::hearth_display_v1::{self, HearthDisplayV1};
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

/// Per-surface storage of the opacity of the black under an overlay.
#[derive(Debug, Default)]
struct DimCell(Cell<f32>);

/// The opacity of the black under the overlay `surface`, 0 until the shell
/// sets it.
pub fn overlay_dim(surface: &WlSurface) -> f32 {
    with_states(surface, |states| {
        states
            .data_map
            .get::<DimCell>()
            .map_or(0.0, |cell| cell.0.get())
    })
}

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
        state.hearth.bind_displays();
        if let Some(primary) = state.hearth.primary_output() {
            send_primary_output_to(&shell, primary);
        }
        shell.confirm_button(protocol_place(state.hearth.confirm_place()));
        shell.button_labels(protocol_labels(state.hearth.button_labels));
        state.hearth.bind_controllers(&shell);
        state.hearth.keyboards.tell_all(&shell);
        shell.primary_touch(state.hearth.touch.on_primary().into());
        shell.app_plays(state.hearth.app_plays().into());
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
            hearth_shell_v1::Request::SetOverlayDim { surface, level } => {
                if role(&surface) != Some(ShellRole::Overlay) {
                    shell.post_error(
                        hearth_shell_v1::Error::Role,
                        "the surface does not have the overlay role",
                    );
                    return;
                }
                let level = (level as f32).clamp(0.0, 1.0);
                let before = with_states(&surface, |states| {
                    let cell = states.data_map.get_or_insert(DimCell::default);
                    cell.0.replace(level)
                });
                if level != before {
                    state.hearth.arrange();
                }
            }
            hearth_shell_v1::Request::ShowHome => state.hearth.show_home(),
            hearth_shell_v1::Request::ShowGame { instance_id } => {
                state.hearth.show_game(&instance_id)
            }
            hearth_shell_v1::Request::TakeOutputPolicy => {
                tracing::info!("the shell takes the output policy");
                state.hearth.displays.take_policy();
            }
            hearth_shell_v1::Request::ConfigureOutputs {
                serial,
                enabled,
                primary,
            } => {
                if !state.hearth.displays.policy_taken() {
                    shell.post_error(
                        hearth_shell_v1::Error::OutputPolicy,
                        "the shell has not taken the output policy",
                    );
                    return;
                }
                let Some(enabled) = words(&enabled) else {
                    shell.post_error(
                        hearth_shell_v1::Error::OutputIds,
                        "the array is not a list of 32-bit ids",
                    );
                    return;
                };
                state.configure_outputs(&enabled, primary, serial);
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
                let Some(ids) = words(&controllers) else {
                    shell.post_error(
                        hearth_shell_v1::Error::PlayerOrder,
                        "the array is not a list of 32-bit ids",
                    );
                    return;
                };
                state.hearth.set_player_order(&ids);
            }
            hearth_shell_v1::Request::SetGameButtons { labels, buttons } => {
                let buttons = words(&buttons).and_then(|values| GameButtons::from_values(&values));
                let (Some(labels), Some(buttons)) = (labels_of(labels), buttons) else {
                    shell.post_error(
                        hearth_shell_v1::Error::GameButtons,
                        "unknown labels, or the array is not one game_button per button",
                    );
                    return;
                };
                state.hearth.inputplumber.set_game_buttons(labels, buttons);
            }
            hearth_shell_v1::Request::SetVibration { enabled } => {
                state.hearth.inputplumber.set_vibration(enabled != 0);
            }
            hearth_shell_v1::Request::TurnOffBuiltInKeyboards { off } => {
                state.turn_off_built_in_keyboards(off != 0);
            }
            hearth_shell_v1::Request::StopVibration => state.hearth.inputplumber.stop_vibration(),
            hearth_shell_v1::Request::SetConfirmButton { choice } => {
                let choice = match choice.into_result() {
                    Ok(hearth_shell_v1::ConfirmChoice::Follow) => ConfirmChoice::Follow,
                    Ok(hearth_shell_v1::ConfirmChoice::Bottom) => ConfirmChoice::Bottom,
                    Err(_) => {
                        shell.post_error(
                            hearth_shell_v1::Error::ConfirmChoice,
                            "unknown choice of the button that confirms",
                        );
                        return;
                    }
                };
                state.hearth.set_confirm(choice);
            }
        }
    }

    fn destroyed(state: &mut Self, _client: ClientId, shell: &HearthShellV1, _data: &()) {
        if state.hearth.shell.as_ref() == Some(shell) {
            tracing::info!("shell gone");
            state.hearth.shell = None;
            state.turn_off_built_in_keyboards(false);
            state.hearth.shell_pressed.clear();
            state.hearth.controller_objects.clear();
            state.hearth.display_objects.clear();
            state.hearth.displays.shell_gone();
            state.hearth.end_input(true);
            state.restore_output_levels();
            state.hearth.arrange();
        }
    }
}

/// The 32-bit integers `array` holds, unless it does not hold whole ones.
fn words(array: &[u8]) -> Option<Vec<u32>> {
    let (chunks, remainder) = array.as_chunks::<{ size_of::<u32>() }>();
    remainder
        .is_empty()
        .then(|| chunks.iter().copied().map(u32::from_ne_bytes).collect())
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

/// The shell's object of a display: the display's id.
impl Dispatch<HearthDisplayV1, DisplayId> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _display: &HearthDisplayV1,
        request: hearth_display_v1::Request,
        _id: &DisplayId,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            hearth_display_v1::Request::Destroy => {}
        }
    }

    fn destroyed(state: &mut Self, _client: ClientId, display: &HearthDisplayV1, id: &DisplayId) {
        if state.hearth.display_objects.get(id) == Some(display) {
            state.hearth.display_objects.remove(id);
        }
    }
}

impl Hearth {
    /// Tells the shell that has just bound of every display, then of their
    /// configuration.
    fn bind_displays(&mut self) {
        let ids: Vec<DisplayId> = self.displays.connected().map(|d| d.id).collect();
        for id in ids {
            send_display(self, id);
        }
        send_output_configuration(self, 0);
    }
}

/// Announces the connected display `id`.
pub fn send_display(hearth: &mut Hearth, id: DisplayId) {
    let (Some(shell), Some(display)) = (
        &hearth.shell,
        hearth.displays.connected().find(|d| d.id == id),
    ) else {
        return;
    };
    let Some(client) = shell.client() else {
        return;
    };
    let object = match client.create_resource::<HearthDisplayV1, DisplayId, State>(
        &hearth.display_handle,
        shell.version(),
        id,
    ) {
        Ok(object) => object,
        Err(error) => {
            tracing::warn!(%error, "cannot announce a display");
            return;
        }
    };
    shell.display(&object, id);
    let description = &display.description;
    object.connector(
        description.connector.clone(),
        u32::from(description.built_in),
    );
    if let Some(identity) = description.identity.clone() {
        object.identity(identity.make, identity.model, identity.serial);
    }
    hearth.display_objects.insert(id, object);
}

/// Tells the shell that the display `id` is gone.
pub fn send_display_removed(hearth: &mut Hearth, id: DisplayId) {
    if let Some(object) = hearth.display_objects.remove(&id) {
        object.removed();
    }
}

/// Sends the configuration in effect, in answer to the request `serial`, or
/// without one when it is 0.
pub fn send_output_configuration(hearth: &Hearth, serial: u32) {
    let Some(shell) = &hearth.shell else {
        return;
    };
    let configuration = hearth.displays.configuration();
    let enabled = configuration
        .enabled
        .iter()
        .flat_map(|id| id.to_ne_bytes())
        .collect();
    shell.output_configuration(serial, enabled, configuration.primary.unwrap_or(0));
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

pub fn send_confirm_button(hearth: &Hearth) {
    if let Some(shell) = &hearth.shell {
        shell.confirm_button(protocol_place(hearth.confirm_place()));
    }
}

pub fn send_app_plays(hearth: &Hearth) {
    if let Some(shell) = &hearth.shell {
        shell.app_plays(hearth.app_plays().into());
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

/// `controller` is the one the input comes from, if it comes from one.
pub fn send_input(hearth: &Hearth, input: ShellInput, controller: Option<ControllerId>) {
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
        } => shell.action(
            protocol_action(action),
            state(pressed),
            time_ms,
            controller.and_then(|id| hearth.controller_objects.get(&id)),
        ),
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

fn labels_of(labels: WEnum<hearth_shell_v1::ButtonLabels>) -> Option<ButtonLabels> {
    Some(match labels.into_result().ok()? {
        hearth_shell_v1::ButtonLabels::Position => ButtonLabels::Position,
        hearth_shell_v1::ButtonLabels::Xbox => ButtonLabels::Xbox,
        hearth_shell_v1::ButtonLabels::Playstation => ButtonLabels::PlayStation,
        hearth_shell_v1::ButtonLabels::Nintendo => ButtonLabels::Nintendo,
    })
}

pub fn protocol_place(place: ConfirmPlace) -> hearth_shell_v1::ConfirmPlace {
    match place {
        ConfirmPlace::Bottom => hearth_shell_v1::ConfirmPlace::Bottom,
        ConfirmPlace::Right => hearth_shell_v1::ConfirmPlace::Right,
    }
}

pub fn protocol_labels(labels: ButtonLabels) -> hearth_shell_v1::ButtonLabels {
    match labels {
        ButtonLabels::Position => hearth_shell_v1::ButtonLabels::Position,
        ButtonLabels::Xbox => hearth_shell_v1::ButtonLabels::Xbox,
        ButtonLabels::PlayStation => hearth_shell_v1::ButtonLabels::Playstation,
        ButtonLabels::Nintendo => hearth_shell_v1::ButtonLabels::Nintendo,
    }
}
