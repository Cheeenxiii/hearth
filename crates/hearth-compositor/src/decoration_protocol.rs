//! `xdg-decoration` ([ADR 0032]): every toplevel is told that the compositor
//! decorates it, and Hearth draws no decoration, so a window shows its
//! content only.
//!
//! Smithay handles the requests but offers version 1 of the global, and
//! Proton's Wayland driver takes up version 2 only. Version 2 allows a
//! decoration on a window that already has a buffer, which Smithay does not
//! refuse, so only the global is Hearth's own.
//!
//! [ADR 0032]: ../../../docs/adr/0032-windows-games-through-proton.md

use smithay::reexports::wayland_server::{
    Client, DataInit, DisplayHandle, GlobalDispatch, New, delegate_dispatch,
};
use smithay::wayland::shell::xdg::ToplevelSurface;
use smithay::wayland::shell::xdg::decoration::{XdgDecorationHandler, XdgDecorationState};
use wayland_protocols::xdg::decoration::zv1::server::zxdg_decoration_manager_v1::ZxdgDecorationManagerV1;
use wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::{
    Mode, ZxdgToplevelDecorationV1,
};

use crate::state::State;

const VERSION: u32 = 2;

pub fn create_global(display: &DisplayHandle) {
    display.create_global::<State, ZxdgDecorationManagerV1, ()>(VERSION, ());
}

impl GlobalDispatch<ZxdgDecorationManagerV1, ()> for State {
    fn bind(
        _state: &mut Self,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<ZxdgDecorationManagerV1>,
        _data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl XdgDecorationHandler for State {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        toplevel.with_pending_state(|state| {
            state.decoration_mode = Some(Mode::ServerSide);
        });
        if toplevel.is_initial_configure_sent() {
            toplevel.send_configure();
        }
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, _mode: Mode) {
        self.new_decoration(toplevel);
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        self.new_decoration(toplevel);
    }
}

delegate_dispatch!(State: [ZxdgDecorationManagerV1: ()] => XdgDecorationState);
delegate_dispatch!(State: [ZxdgToplevelDecorationV1: ToplevelSurface] => XdgDecorationState);
