//! Popups: the menus, lists and tooltips of a client, drawn over the toplevel
//! they belong to, at its scale and where the client puts them.
//!
//! They take no input of their own. The keyboard stays with the toplevel,
//! which is where Wine expects it.

use smithay::desktop::{PopupKind, find_popup_root_surface};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::get_parent;
use smithay::wayland::shell::xdg::{PopupSurface, PositionerState};

use crate::state::Hearth;

impl Hearth {
    pub fn add_popup(&mut self, popup: PopupSurface, positioner: PositionerState) {
        place(&popup, positioner);
        if let Err(error) = self.popups.track_popup(PopupKind::Xdg(popup)) {
            tracing::debug!(%error, "a popup came after its parent left");
        }
    }

    pub fn reposition_popup(
        &mut self,
        popup: &PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        place(popup, positioner);
        popup.send_repositioned(token);
    }

    /// Follows a commit on `surface`: sends the initial configure of a popup
    /// on its first one.
    pub fn popup_committed(&mut self, surface: &WlSurface) {
        self.popups.commit(surface);
        if let Some(PopupKind::Xdg(popup)) = self.popups.find_popup(surface)
            && !popup.is_initial_configure_sent()
            && let Err(error) = popup.send_configure()
        {
            tracing::debug!(%error, "cannot configure a popup");
        }
    }

    pub fn remove_popup(&mut self, popup: &PopupSurface) {
        self.popups.cleanup();
        if let Some(parent) = popup.get_parent_surface() {
            let toplevel = self.toplevel_surface(&parent);
            self.toplevel_committed(&toplevel, &parent);
        }
    }

    /// The toplevel surface that `surface` is shown with: the root of its
    /// tree, or for a popup that of the toplevel it belongs to.
    pub fn toplevel_surface(&self, surface: &WlSurface) -> WlSurface {
        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }
        self.popups
            .find_popup(&root)
            .and_then(|popup| find_popup_root_surface(&popup).ok())
            .unwrap_or(root)
    }
}

fn place(popup: &PopupSurface, positioner: PositionerState) {
    popup.with_pending_state(|state| {
        state.geometry = positioner.get_geometry();
        state.positioner = positioner;
    });
}
