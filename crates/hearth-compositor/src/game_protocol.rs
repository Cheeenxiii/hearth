//! `hearth_game_v1`: the screens of dual-screen games, the size of display a game is shown, and
//! how many of its pictures were.

use std::cell::Cell;

use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::wayland::compositor::with_states;

use crate::protocols::hearth_game::hearth_game_v1::{self, HearthGameV1};
use crate::state::{ClientState, State, logical_size};
use crate::windows::ClientKind;

const VERSION: u32 = 1;

/// Highest valid screen index.
const LAST_SCREEN: u32 = 1;

/// Per-surface storage of the screen a game assigned to its toplevel.
#[derive(Debug, Default)]
struct ScreenCell(Cell<Option<u32>>);

/// The screen assigned to `surface`, if any.
fn assigned_screen(surface: &WlSurface) -> Option<u32> {
    with_states(surface, |states| {
        states
            .data_map
            .get::<ScreenCell>()
            .and_then(|cell| cell.0.get())
    })
}

/// The screen of a game toplevel: 0 unless the game assigned another.
pub fn screen(surface: &WlSurface) -> u32 {
    assigned_screen(surface).unwrap_or(0)
}

/// Global data: the global is visible to game clients only.
pub struct GameGlobal;

pub fn create_global(display: &DisplayHandle) {
    display.create_global::<State, HearthGameV1, GameGlobal>(VERSION, GameGlobal);
}

impl GlobalDispatch<HearthGameV1, GameGlobal> for State {
    fn bind(
        state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<HearthGameV1>,
        _global_data: &GameGlobal,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let game = data_init.init(resource, ());
        send_display_size(state, &game);
    }

    fn can_view(client: Client, _global_data: &GameGlobal) -> bool {
        client
            .get_data::<ClientState>()
            .is_some_and(|data| matches!(data.kind, ClientKind::Game { .. }))
    }
}

impl Dispatch<HearthGameV1, ()> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        game: &HearthGameV1,
        request: hearth_game_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            hearth_game_v1::Request::Destroy => {}
            hearth_game_v1::Request::SetScreen { toplevel, screen } => {
                set_screen(state, game, &toplevel, screen);
            }
            hearth_game_v1::Request::SetDisplayHeight { height: 0 } => {
                game.post_error(hearth_game_v1::Error::InvalidHeight, "a display has lines");
            }
            hearth_game_v1::Request::SetDisplayHeight { height } => {
                if let Some(id) = instance_id(client) {
                    state.hearth.set_display_height(&id, height);
                }
            }
            hearth_game_v1::Request::CountFrames => {
                send_display_size(state, game);
                if let Some(id) = instance_id(client) {
                    game.frames(state.hearth.game_frames(&id));
                }
            }
        }
    }
}

fn send_display_size(state: &State, game: &HearthGameV1) {
    if let Some(size) = state.hearth.primary_output().map(logical_size) {
        game.display_size(size.w.unsigned_abs(), size.h.unsigned_abs());
    }
}

/// The instance id of the game that `client` belongs to.
fn instance_id(client: &Client) -> Option<String> {
    match &client.get_data::<ClientState>()?.kind {
        ClientKind::Game { instance_id, .. } => Some(instance_id.clone()),
        ClientKind::Shell | ClientKind::Untrusted => None,
    }
}

fn set_screen(state: &mut State, game: &HearthGameV1, toplevel: &XdgToplevel, screen: u32) {
    if screen > LAST_SCREEN {
        game.post_error(
            hearth_game_v1::Error::InvalidScreen,
            format!("screen {screen} does not exist"),
        );
        return;
    }
    let toplevels = state.hearth.xdg_shell_state.toplevel_surfaces();
    let Some(target) = toplevels.iter().find(|t| t.xdg_toplevel() == toplevel) else {
        return;
    };
    if target.is_initial_configure_sent() {
        game.post_error(
            hearth_game_v1::Error::AlreadyConfigured,
            "the toplevel has already been committed",
        );
        return;
    }
    // A committed toplevel without an assigned screen is screen 0 for good;
    // one not yet committed may still be assigned another.
    let taken = toplevels.iter().any(|other| {
        other != target
            && other.xdg_toplevel().id().same_client_as(&toplevel.id())
            && match assigned_screen(other.wl_surface()) {
                Some(assigned) => assigned == screen,
                None => screen == 0 && other.is_initial_configure_sent(),
            }
    });
    if taken {
        game.post_error(
            hearth_game_v1::Error::ScreenTaken,
            format!("another toplevel already shows screen {screen}"),
        );
        return;
    }
    with_states(target.wl_surface(), |states| {
        states
            .data_map
            .get_or_insert(ScreenCell::default)
            .0
            .set(Some(screen));
    });
}
