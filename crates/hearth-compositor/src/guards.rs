//! Requests of a client that Smithay 0.7.1 does not survive: they are refused
//! here, with an error of their protocol, and every other one is left to
//! Smithay. Its later versions refuse a subsurface placed beside itself and an
//! empty pool.

use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::reexports::wayland_server::protocol::wl_shm_pool::{self, WlShmPool};
use smithay::reexports::wayland_server::protocol::wl_subcompositor::{self, WlSubcompositor};
use smithay::reexports::wayland_server::protocol::wl_subsurface::{self, WlSubsurface};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, DataInit, Dispatch, DisplayHandle, Resource};
use smithay::wayland::compositor::{CompositorState, SubsurfaceUserData, get_children, get_parent};
use smithay::wayland::shm::{ShmPoolUserData, ShmState};

use crate::state::State;

/// Most subsurfaces in one another. Smithay follows them with a function that
/// calls itself, for which the stack ends at some depth.
const NESTING_LIMIT: usize = 32;

impl Dispatch<WlSubcompositor, ()> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        subcompositor: &WlSubcompositor,
        request: wl_subcompositor::Request,
        data: &(),
        display: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let wl_subcompositor::Request::GetSubsurface {
            surface, parent, ..
        } = &request
            && ancestors(parent) + 1 + descendants(surface) > NESTING_LIMIT
        {
            subcompositor.post_error(
                wl_subcompositor::Error::BadParent,
                "too many subsurfaces in one another",
            );
            return;
        }
        <CompositorState as Dispatch<WlSubcompositor, (), Self>>::request(
            state,
            client,
            subcompositor,
            request,
            data,
            display,
            data_init,
        );
    }
}

/// How many surfaces `surface` is in.
fn ancestors(surface: &WlSurface) -> usize {
    std::iter::successors(get_parent(surface), get_parent).count()
}

/// How many surfaces are in one another under `surface`.
fn descendants(surface: &WlSurface) -> usize {
    let children = get_children(surface);
    let deepest = children.iter().map(|child| 1 + descendants(child)).max();
    deepest.unwrap_or(0)
}

impl Dispatch<WlSubsurface, SubsurfaceUserData> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        subsurface: &WlSubsurface,
        request: wl_subsurface::Request,
        data: &SubsurfaceUserData,
        display: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let wl_subsurface::Request::PlaceAbove { sibling }
        | wl_subsurface::Request::PlaceBelow { sibling } = &request
            && sibling == data.surface()
        {
            subsurface.post_error(
                wl_subsurface::Error::BadSurface,
                "a subsurface is not its own sibling",
            );
            return;
        }
        <CompositorState as Dispatch<WlSubsurface, SubsurfaceUserData, Self>>::request(
            state, client, subsurface, request, data, display, data_init,
        );
    }

    fn destroyed(
        state: &mut Self,
        client: ClientId,
        subsurface: &WlSubsurface,
        data: &SubsurfaceUserData,
    ) {
        <CompositorState as Dispatch<WlSubsurface, SubsurfaceUserData, Self>>::destroyed(
            state, client, subsurface, data,
        );
    }
}

impl Dispatch<WlShmPool, ShmPoolUserData> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        pool: &WlShmPool,
        request: wl_shm_pool::Request,
        data: &ShmPoolUserData,
        display: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let wl_shm_pool::Request::Resize { size } = request
            && size <= 0
        {
            pool.post_error(wl_shm::Error::InvalidFd, "a pool is never empty");
            return;
        }
        <ShmState as Dispatch<WlShmPool, ShmPoolUserData, Self>>::request(
            state, client, pool, request, data, display, data_init,
        );
    }
}
