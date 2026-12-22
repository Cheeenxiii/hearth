//! Popups: the menus, lists and tooltips of a client, drawn over the toplevel
//! they belong to, at its scale and where the client puts them.
//!
//! They take no input. The keyboard stays with the toplevel, which is where
//! Wine expects it.

use smithay::desktop::PopupKind;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};
use smithay::wayland::compositor::{get_parent, with_states};
use smithay::wayland::shell::xdg::{PopupSurface, PositionerState, XdgPopupSurfaceData};

use crate::state::Hearth;
use crate::windows::Toplevel;

/// A popup of a toplevel.
#[derive(Debug)]
pub struct Popup {
    surface: PopupSurface,
    /// The surface it was opened on: that of the toplevel, or of a popup
    /// opened before it.
    parent: WlSurface,
}

impl Toplevel {
    /// The surface trees the toplevel shows, topmost first: its popups, the
    /// last opened on top, then its own. Each is named by its root, with
    /// where that is on the surface of the toplevel.
    pub fn trees(&self) -> Vec<(WlSurface, Point<i32, Logical>)> {
        let Some(root) = self.surface() else {
            return Vec::new();
        };
        let mut trees = vec![(root.clone(), Point::default())];
        // Where the window geometry of each tree starts, which is what the
        // place of a popup is relative to.
        let mut corners = vec![self.window.geometry().loc];
        for popup in &self.popups {
            let Some(parent) = trees.iter().position(|(tree, _)| *tree == popup.parent) else {
                continue;
            };
            let corner = corners[parent] + popup.place();
            let surface = popup.surface.wl_surface().clone();
            let geometry = PopupKind::Xdg(popup.surface.clone()).geometry();
            trees.push((surface, corner - geometry.loc));
            corners.push(corner);
        }
        trees.reverse();
        trees
    }

    /// Whether `surface` is the root of one of the toplevel's trees.
    fn shows_tree(&self, surface: &WlSurface) -> bool {
        self.surface() == Some(surface)
            || self
                .popups
                .iter()
                .any(|popup| popup.surface.wl_surface() == surface)
    }
}

impl Popup {
    /// Where the client puts the popup, relative to its parent.
    fn place(&self) -> Point<i32, Logical> {
        with_states(self.surface.wl_surface(), |states| {
            states
                .data_map
                .get::<XdgPopupSurfaceData>()
                .and_then(|data| data.lock().ok().map(|data| data.current.geometry.loc))
                .unwrap_or_default()
        })
    }
}

impl Hearth {
    /// Follows a new popup. One whose parent is not shown is dismissed, so
    /// that parents always come first and never form a circle.
    pub fn add_popup(&mut self, popup: PopupSurface, positioner: PositionerState) {
        set_place(&popup, positioner);
        let toplevel = popup.get_parent_surface().and_then(|parent| {
            let toplevel = self.toplevels.iter_mut().find(|t| t.shows_tree(&parent))?;
            Some((toplevel, parent))
        });
        match toplevel {
            Some((toplevel, parent)) => toplevel.popups.push(Popup {
                surface: popup,
                parent,
            }),
            None => popup.send_popup_done(),
        }
    }

    /// Follows a commit on `surface`: sends the initial configure of a popup
    /// on its first one.
    pub fn popup_committed(&mut self, surface: &WlSurface) {
        let popup = self
            .toplevels
            .iter()
            .flat_map(|t| &t.popups)
            .find(|popup| popup.surface.wl_surface() == surface);
        if let Some(popup) = popup
            && !popup.surface.is_initial_configure_sent()
            && let Err(error) = popup.surface.send_configure()
        {
            tracing::debug!(%error, "cannot configure a popup");
        }
    }

    /// Follows the end of a popup, which dismisses those opened on it.
    pub fn remove_popup(&mut self, popup: &PopupSurface) {
        let Some(index) = self
            .toplevels
            .iter()
            .position(|t| t.popups.iter().any(|p| p.surface == *popup))
        else {
            return;
        };
        let mut gone = vec![popup.wl_surface().clone()];
        self.toplevels[index].popups.retain(|p| {
            if p.surface == *popup {
                return false;
            }
            let dismissed = gone.contains(&p.parent);
            if dismissed {
                p.surface.send_popup_done();
                gone.push(p.surface.wl_surface().clone());
            }
            !dismissed
        });
        self.popups_changed(index);
    }

    /// The surface of the toplevel that shows `surface`, or the root of its
    /// tree when none does.
    pub fn toplevel_surface(&self, surface: &WlSurface) -> WlSurface {
        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }
        self.toplevels
            .iter()
            .find(|t| t.shows_tree(&root))
            .and_then(Toplevel::surface)
            .cloned()
            .unwrap_or(root)
    }
}

pub fn reposition(popup: &PopupSurface, positioner: PositionerState, token: u32) {
    set_place(popup, positioner);
    popup.send_repositioned(token);
}

fn set_place(popup: &PopupSurface, positioner: PositionerState) {
    popup.with_pending_state(|state| {
        state.geometry = positioner.get_geometry();
        state.positioner = positioner;
    });
}
