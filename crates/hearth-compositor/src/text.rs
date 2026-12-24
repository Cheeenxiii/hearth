//! Text typed on the on-screen keyboard into a program (ADR 0035).
//!
//! `text-input-v3` is for the programs. `input-method-unstable-v2`, which
//! commits text to a program that has it, and `virtual-keyboard-unstable-v1`,
//! which presses keys for any other, are for the shell alone: a client that
//! had them could type into the program in front. Smithay connects the three.

use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::zwp_text_input_v3::{
    self, ZwpTextInputV3,
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, delegate_dispatch,
};
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::input_method::{InputMethodHandler, InputMethodManagerState, PopupSurface};
use smithay::wayland::text_input::{TextInputManagerState, TextInputUserData};
use smithay::wayland::virtual_keyboard::VirtualKeyboardManagerState;
use smithay::{delegate_input_method_manager, delegate_virtual_keyboard_manager};

use crate::state::{ClientState, State};
use crate::windows::ClientKind;

pub fn create_globals(display: &DisplayHandle) {
    TextInputManagerState::new::<State>(display);
    InputMethodManagerState::new::<State, _>(display, is_shell);
    VirtualKeyboardManagerState::new::<State, _>(display, is_shell);
}

fn is_shell(client: &Client) -> bool {
    client
        .get_data::<ClientState>()
        .is_some_and(|data| data.kind == ClientKind::Shell)
}

impl GlobalDispatch<ZwpTextInputManagerV3, ()> for State {
    fn bind(
        state: &mut Self,
        handle: &DisplayHandle,
        client: &Client,
        resource: New<ZwpTextInputManagerV3>,
        data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        <TextInputManagerState as GlobalDispatch<_, _, State>>::bind(
            state, handle, client, resource, data, data_init,
        );
    }

    fn can_view(client: Client, _data: &()) -> bool {
        client
            .get_data::<ClientState>()
            .is_some_and(|data| matches!(data.kind, ClientKind::Game { .. }))
    }
}

/// Whether every enumeration of `request` has a value the protocol knows, and
/// its rectangle a size. Smithay panics on others, which any program can send.
fn is_known(request: &zwp_text_input_v3::Request) -> bool {
    match request {
        zwp_text_input_v3::Request::SetTextChangeCause { cause } => cause.into_result().is_ok(),
        zwp_text_input_v3::Request::SetContentType { hint, purpose } => {
            hint.into_result().is_ok() && purpose.into_result().is_ok()
        }
        zwp_text_input_v3::Request::SetCursorRectangle { width, height, .. } => {
            *width >= 0 && *height >= 0
        }
        _ => true,
    }
}

impl Dispatch<ZwpTextInputV3, TextInputUserData> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        text_input: &ZwpTextInputV3,
        request: zwp_text_input_v3::Request,
        data: &TextInputUserData,
        handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if !is_known(&request) {
            tracing::debug!(?request, "text input request with an unknown value ignored");
            return;
        }
        <TextInputManagerState as Dispatch<_, _, State>>::request(
            state, client, text_input, request, data, handle, data_init,
        );
    }

    fn destroyed(
        state: &mut Self,
        client: ClientId,
        text_input: &ZwpTextInputV3,
        data: &TextInputUserData,
    ) {
        <TextInputManagerState as Dispatch<_, _, State>>::destroyed(
            state, client, text_input, data,
        );
    }
}

/// The keyboard of the shell is a toplevel with a role of its own, so the
/// popups of an input method are not shown.
impl InputMethodHandler for State {
    fn new_popup(&mut self, _surface: PopupSurface) {}

    fn dismiss_popup(&mut self, _surface: PopupSurface) {}

    fn popup_repositioned(&mut self, _surface: PopupSurface) {}

    fn parent_geometry(&self, _parent: &WlSurface) -> Rectangle<i32, Logical> {
        Rectangle::default()
    }
}

delegate_dispatch!(State: [ZwpTextInputManagerV3: ()] => TextInputManagerState);
delegate_input_method_manager!(State);
delegate_virtual_keyboard_manager!(State);
