//! Wayland protocol handlers.
//!
//! The standard globals are the minimum a game needs: surfaces and their
//! viewports, shared memory and dmabuf buffers, outputs, `xdg_shell`
//! toplevels and their decoration, and a seat with a keyboard. The seat never
//! has a pointer, so no client can show a cursor. The shell also sees
//! `wp_security_context_manager_v1`, through which it connects games.

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::utils::on_commit_buffer_handler;
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::output::Output;
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::utils::Serial;
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{CompositorClientState, CompositorHandler, CompositorState};
use smithay::wayland::dmabuf::{DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier};
use smithay::wayland::output::OutputHandler;
use smithay::wayland::security_context::{
    SecurityContext, SecurityContextHandler, SecurityContextListenerSource,
};
use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
};
use smithay::wayland::shm::{ShmHandler, ShmState};
use smithay::{
    delegate_compositor, delegate_dmabuf, delegate_output, delegate_seat,
    delegate_security_context, delegate_shm, delegate_viewporter, delegate_xdg_decoration,
    delegate_xdg_shell,
};

use crate::accept::Resilient;
use crate::shell_protocol;
use crate::state::{ClientState, State};
use crate::windows::{ClientKind, root_surface};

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
        on_commit_buffer_handler::<Self>(surface);

        let root = root_surface(surface);
        self.hearth.toplevel_committed(&root, surface);
        self.snapshot_home(&root);
    }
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

    /// Popups are dismissed.
    fn new_popup(&mut self, surface: PopupSurface, _positioner: PositionerState) {
        surface.send_popup_done();
    }

    fn grab(&mut self, _surface: PopupSurface, _seat: WlSeat, _serial: Serial) {}

    fn reposition_request(
        &mut self,
        _surface: PopupSurface,
        _positioner: PositionerState,
        _token: u32,
    ) {
    }
}

/// Every toplevel is told that the compositor decorates it, and Hearth draws
/// no decoration: a window shows its content only.
impl XdgDecorationHandler for State {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        toplevel.with_pending_state(|state| {
            state.decoration_mode = Some(DecorationMode::ServerSide);
        });
        if toplevel.is_initial_configure_sent() {
            toplevel.send_configure();
        }
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, _mode: DecorationMode) {
        self.new_decoration(toplevel);
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        self.new_decoration(toplevel);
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
}

impl OutputHandler for State {
    fn output_bound(&mut self, output: Output, wl_output: WlOutput) {
        shell_protocol::output_bound(&self.hearth, &output, &wl_output);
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
delegate_xdg_decoration!(State);
delegate_viewporter!(State);
delegate_seat!(State);
delegate_output!(State);
delegate_security_context!(State);
