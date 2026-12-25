//! Wayland protocol handlers.
//!
//! The standard globals are the minimum a game needs: surfaces and their
//! viewports, shared memory and dmabuf buffers, outputs, `xdg_shell`
//! toplevels, and a seat with a keyboard, and with touch while there is a
//! touch screen. The seat has a pointer only while a program that the shell
//! opened with one is in front (ADR 0056), so no other client can show a
//! cursor, and none can ask for one of the usual shapes. The shell also sees
//! `wp_security_context_manager_v1`, through which it connects games. Games
//! do not see `xdg-output`: it would tell the real size of an output to one
//! that is shown a smaller one. The protocols for text are in `text`.

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::utils::on_commit_buffer_handler;
use smithay::input::pointer::CursorImageStatus;
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::output::Output;
use smithay::reexports::wayland_protocols::xdg::xdg_output::zv1::server::zxdg_output_manager_v1::ZxdgOutputManagerV1;
use smithay::reexports::wayland_protocols::xdg::xdg_output::zv1::server::zxdg_output_v1::ZxdgOutputV1;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_keyboard::WlKeyboard;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_pointer::WlPointer;
use smithay::reexports::wayland_server::protocol::wl_seat::{self, WlSeat};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::protocol::wl_touch::WlTouch;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, delegate_dispatch,
    delegate_global_dispatch,
};
use smithay::utils::Serial;
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    BufferAssignment, CompositorClientState, CompositorHandler, CompositorState, SurfaceAttributes,
    with_states,
};
use smithay::wayland::dmabuf::{DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier};
use smithay::wayland::output::{
    OutputHandler, OutputManagerState, OutputUserData, WlOutputData, XdgOutputUserData,
};
use smithay::wayland::seat::{
    KeyboardUserData, PointerUserData, SeatGlobalData, SeatUserData, TouchUserData,
};
use smithay::wayland::security_context::{
    SecurityContext, SecurityContextHandler, SecurityContextListenerSource,
};
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
};
use smithay::wayland::shm::{ShmHandler, ShmState};
use smithay::{
    delegate_compositor, delegate_dmabuf, delegate_security_context, delegate_shm,
    delegate_viewporter, delegate_xdg_shell,
};

use crate::accept::Resilient;
use crate::popups;
use crate::shell_protocol;
use crate::state::{ClientState, State};
use crate::windows::ClientKind;

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.hearth.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        match client.get_data::<ClientState>() {
            Some(data) => &data.compositor,
            None => unreachable!("every client is inserted with a ClientState"),
        }
    }

    fn commit(&mut self, surface: &WlSurface) {
        let drawn = attaches_buffer(surface);
        on_commit_buffer_handler::<Self>(surface);

        self.hearth.cursor_committed(surface);
        self.hearth.popup_committed(surface);
        let toplevel = self.hearth.toplevel_surface(surface);
        self.hearth.toplevel_committed(&toplevel, surface);
        if drawn {
            self.hearth.game_drew(&toplevel);
        }
        self.snapshot_home(&toplevel);
    }
}

/// Whether the commit of `surface` under way gives it a new picture.
fn attaches_buffer(surface: &WlSurface) -> bool {
    with_states(surface, |states| {
        let mut attributes = states.cached_state.get::<SurfaceAttributes>();
        matches!(
            attributes.current().buffer,
            Some(BufferAssignment::NewBuffer(_))
        )
    })
}

impl BufferHandler for State {
    fn buffer_destroyed(&mut self, _buffer: &WlBuffer) {}
}

impl ShmHandler for State {
    fn shm_state(&self) -> &ShmState {
        &self.hearth.shm_state
    }
}

impl DmabufHandler for State {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.hearth.dmabuf_state
    }

    fn dmabuf_imported(
        &mut self,
        _global: &DmabufGlobal,
        dmabuf: Dmabuf,
        notifier: ImportNotifier,
    ) {
        if self.backend.import_dmabuf(&dmabuf) {
            if notifier.successful::<State>().is_err() {
                tracing::debug!("client left before its dmabuf was imported");
            }
        } else {
            notifier.failed();
        }
    }
}

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.hearth.xdg_shell_state
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let kind = surface
            .wl_surface()
            .client()
            .and_then(|client| client.get_data::<ClientState>().map(|d| d.kind.clone()))
            .unwrap_or(ClientKind::Untrusted);
        self.hearth.add_toplevel(surface, kind);
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        self.retain_frame_of_gone_client(surface.wl_surface());
        self.hearth.remove_toplevel(&surface);
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        self.hearth.answer_state_request(&surface);
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        self.hearth.answer_state_request(&surface);
    }

    fn fullscreen_request(&mut self, surface: ToplevelSurface, output: Option<WlOutput>) {
        let output = output.as_ref().and_then(Output::from_resource);
        self.hearth.request_fullscreen(&surface, true, output);
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        self.hearth.request_fullscreen(&surface, false, None);
    }

    fn parent_changed(&mut self, surface: ToplevelSurface) {
        self.hearth.parent_changed(&surface);
    }

    fn new_popup(&mut self, surface: PopupSurface, _positioner: PositionerState) {
        self.hearth.add_popup(surface);
    }

    fn popup_destroyed(&mut self, surface: PopupSurface) {
        self.hearth.remove_popup(&surface);
    }

    fn grab(&mut self, _surface: PopupSurface, _seat: WlSeat, _serial: Serial) {}

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        popups::reposition(&surface, positioner, token);
    }
}

impl SeatHandler for State {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<State> {
        &mut self.hearth.seat_state
    }

    fn focus_changed(&mut self, _seat: &Seat<Self>, _focused: Option<&WlSurface>) {}

    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        self.hearth.set_cursor(image);
    }
}

impl Dispatch<WlSeat, SeatUserData<State>> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        resource: &WlSeat,
        request: wl_seat::Request,
        data: &SeatUserData<State>,
        handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if matches!(request, wl_seat::Request::GetPointer { .. }) {
            state.pointer_requested(client);
        }
        <SeatState<State> as Dispatch<WlSeat, SeatUserData<State>, Self>>::request(
            state, client, resource, request, data, handle, data_init,
        );
    }

    fn destroyed(
        state: &mut Self,
        client: ClientId,
        resource: &WlSeat,
        data: &SeatUserData<State>,
    ) {
        <SeatState<State> as Dispatch<WlSeat, SeatUserData<State>, Self>>::destroyed(
            state, client, resource, data,
        );
    }
}

impl OutputHandler for State {
    fn output_bound(&mut self, output: Output, wl_output: WlOutput) {
        shell_protocol::output_bound(&self.hearth, &output, &wl_output);
        self.hearth.offer_mode(&output, &wl_output);
    }
}

impl GlobalDispatch<ZxdgOutputManagerV1, ()> for State {
    fn bind(
        state: &mut Self,
        handle: &DisplayHandle,
        client: &Client,
        resource: New<ZxdgOutputManagerV1>,
        data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        <OutputManagerState as GlobalDispatch<ZxdgOutputManagerV1, (), Self>>::bind(
            state, handle, client, resource, data, data_init,
        );
    }

    fn can_view(client: Client, (): &()) -> bool {
        !client
            .get_data::<ClientState>()
            .is_some_and(|data| matches!(data.kind, ClientKind::Game { .. }))
    }
}

impl SecurityContextHandler for State {
    fn context_created(&mut self, source: SecurityContextListenerSource, context: SecurityContext) {
        let kind = ClientKind::from_security_context(Some(&context));
        tracing::info!(?kind, app_id = ?context.app_id, "security context created");
        let source = Resilient::new(source, "security context");
        let inserted = self
            .hearth
            .loop_handle
            .insert_source(source, move |stream, _, state| {
                state.hearth.insert_client(stream, kind.clone());
            });
        if let Err(error) = inserted {
            tracing::error!(error = %error.error, "cannot listen on a security context");
        }
    }
}

delegate_compositor!(State);
delegate_shm!(State);
delegate_dmabuf!(State);
delegate_xdg_shell!(State);
delegate_viewporter!(State);
delegate_global_dispatch!(State: [WlSeat: SeatGlobalData<State>] => SeatState<State>);
delegate_dispatch!(State: [WlPointer: PointerUserData<State>] => SeatState<State>);
delegate_dispatch!(State: [WlKeyboard: KeyboardUserData<State>] => SeatState<State>);
delegate_dispatch!(State: [WlTouch: TouchUserData<State>] => SeatState<State>);
delegate_global_dispatch!(State: [WlOutput: WlOutputData] => OutputManagerState);
delegate_dispatch!(State: [WlOutput: OutputUserData] => OutputManagerState);
delegate_dispatch!(State: [ZxdgOutputManagerV1: ()] => OutputManagerState);
delegate_dispatch!(State: [ZxdgOutputV1: XdgOutputUserData] => OutputManagerState);
delegate_security_context!(State);
