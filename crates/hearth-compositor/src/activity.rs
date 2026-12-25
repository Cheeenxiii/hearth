//! What the player does, for a shell that has no focus ([ADR 0012]), and the
//! apps that keep the console awake while they play ([ADR 0041]).
//!
//! The shell follows the activity of the seat with `ext-idle-notify-v1`. An
//! app says that it plays with `idle-inhibit-unstable-v1`, which no other client
//! sees; that counts while its surface is in front of a lit picture.
//!
//! [ADR 0012]: ../../../docs/adr/0012-shell-protocol-input-and-outputs.md
//! [ADR 0041]: ../../../docs/adr/0041-recipes.md

use std::time::{Duration, Instant};

use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_protocols::ext::idle_notify::v1::server::ext_idle_notification_v1::ExtIdleNotificationV1;
use smithay::reexports::wayland_protocols::ext::idle_notify::v1::server::ext_idle_notifier_v1::ExtIdleNotifierV1;
use smithay::reexports::wayland_protocols::wp::idle_inhibit::zv1::server::zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1;
use smithay::reexports::wayland_protocols::wp::idle_inhibit::zv1::server::zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, DisplayHandle, GlobalDispatch, New, Resource, delegate_dispatch,
};
use smithay::wayland::compositor::get_parent;
use smithay::wayland::idle_inhibit::inhibitor::IdleInhibitorState;
use smithay::wayland::idle_inhibit::{IdleInhibitHandler, IdleInhibitManagerState};
use smithay::wayland::idle_notify::{
    IdleNotificationUserData, IdleNotifierHandler, IdleNotifierState,
};

use crate::shell_protocol;
use crate::stage::Foreground;
use crate::state::{ClientState, Hearth, State};
use crate::windows::{ClientKind, Program, Toplevel};

/// An app that plays with nobody there keeps the console awake no longer than
/// this after the last input.
const LONGEST_INHIBITION: Duration = Duration::from_secs(4 * 60 * 60);

pub struct Activity {
    notifier: IdleNotifierState<State>,
    /// The surfaces of the inhibitors, one for each.
    inhibitors: Vec<WlSurface>,
    last_input: Instant,
    /// A timer runs to the end of [`LONGEST_INHIBITION`].
    is_timed: bool,
    /// What the shell was last told.
    app_plays: bool,
}

impl Activity {
    pub fn new(display: &DisplayHandle, loop_handle: &LoopHandle<'static, State>) -> Activity {
        IdleInhibitManagerState::new::<State>(display);
        Activity {
            notifier: IdleNotifierState::new(display, loop_handle.clone()),
            inhibitors: Vec::new(),
            last_input: Instant::now(),
            is_timed: false,
            app_plays: false,
        }
    }

    /// The time an app still keeps the console awake without an input.
    fn inhibition_left(&self, now: Instant) -> Duration {
        inhibition_left(now.duration_since(self.last_input))
    }
}

fn inhibition_left(since_input: Duration) -> Duration {
    LONGEST_INHIBITION.saturating_sub(since_input)
}

impl Hearth {
    /// The player pressed or touched something. The shell is told after it is
    /// told of the input itself, whose only effect may be to light the screen.
    pub fn player_active(&mut self) {
        self.activity.last_input = Instant::now();
        self.activity.notifier.notify_activity(&self.seat);
    }

    /// Whether an app in front keeps the console awake.
    pub fn app_plays(&self) -> bool {
        self.activity.app_plays
    }

    /// Whether the program in the foreground is an app, which may hold
    /// controllers that nothing else here reads.
    pub fn app_in_foreground(&self) -> bool {
        self.app_windows().next().is_some()
    }

    /// Tells the shell whether an app that plays is in front. One that starts
    /// while the picture is dimmed or off does not light it.
    pub fn follow_app(&mut self) {
        self.activity.inhibitors.retain(Resource::is_alive);
        let plays = !self.withholds_input()
            && !self.activity.inhibition_left(Instant::now()).is_zero()
            && self
                .activity
                .inhibitors
                .iter()
                .any(|surface| self.is_in_front(surface));
        if std::mem::replace(&mut self.activity.app_plays, plays) != plays {
            self.activity.notifier.set_is_inhibited(plays);
            shell_protocol::send_app_plays(self);
        }
        if plays && !self.activity.is_timed {
            self.time_inhibition();
        }
    }

    /// The windows of the program in the foreground, if it is an app.
    fn app_windows(&self) -> impl Iterator<Item = &Toplevel> {
        let foreground = match self.stage.foreground() {
            Foreground::Game(instance_id) => Some(instance_id),
            Foreground::Home => None,
        };
        self.toplevels.iter().filter(move |toplevel| {
            let ClientKind::Game {
                instance_id,
                program: Program::App,
            } = &toplevel.kind
            else {
                return false;
            };
            toplevel.mapped && Some(instance_id) == foreground
        })
    }

    /// Whether `surface` belongs to a window of the app in the foreground, and
    /// it and every surface that carries it have a picture. One that another
    /// window of the app covers counts.
    fn is_in_front(&self, surface: &WlSurface) -> bool {
        let mut carriers = std::iter::successors(Some(surface.clone()), get_parent);
        if !carriers.all(|surface| has_picture(&surface)) {
            return false;
        }
        let root = self.toplevel_surface(surface);
        self.app_windows()
            .any(|toplevel| toplevel.surface() == Some(&root))
    }

    /// Wakes the event loop when the inhibition ends, which is looked at after
    /// each dispatch.
    fn time_inhibition(&mut self) {
        let left = self.activity.inhibition_left(Instant::now());
        let timed = self
            .loop_handle
            .insert_source(Timer::from_duration(left), |now, (), state| {
                let activity = &mut state.hearth.activity;
                let left = activity.inhibition_left(now);
                if left.is_zero() || activity.inhibitors.is_empty() {
                    activity.is_timed = false;
                    TimeoutAction::Drop
                } else {
                    TimeoutAction::ToDuration(left)
                }
            });
        match timed {
            Ok(_) => self.activity.is_timed = true,
            Err(error) => tracing::error!(%error, "cannot time the inhibition"),
        }
    }
}

impl IdleNotifierHandler for State {
    fn idle_notifier_state(&mut self) -> &mut IdleNotifierState<State> {
        &mut self.hearth.activity.notifier
    }
}

impl IdleInhibitHandler for State {
    fn inhibit(&mut self, surface: WlSurface) {
        self.hearth.activity.inhibitors.push(surface);
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        let inhibitors = &mut self.hearth.activity.inhibitors;
        if let Some(index) = inhibitors.iter().position(|other| *other == surface) {
            inhibitors.swap_remove(index);
        }
    }
}

fn has_picture(surface: &WlSurface) -> bool {
    with_renderer_surface_state(surface, |state| state.buffer().is_some()).unwrap_or(false)
}

fn is(client: &Client, matches: impl Fn(&ClientKind) -> bool) -> bool {
    client
        .get_data::<ClientState>()
        .is_some_and(|data| matches(&data.kind))
}

impl GlobalDispatch<ExtIdleNotifierV1, ()> for State {
    fn bind(
        _state: &mut Self,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<ExtIdleNotifierV1>,
        _data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }

    fn can_view(client: Client, _data: &()) -> bool {
        is(&client, |kind| *kind == ClientKind::Shell)
    }
}

impl GlobalDispatch<ZwpIdleInhibitManagerV1, ()> for State {
    fn bind(
        _state: &mut Self,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<ZwpIdleInhibitManagerV1>,
        _data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }

    fn can_view(client: Client, _data: &()) -> bool {
        is(&client, |kind| {
            matches!(
                kind,
                ClientKind::Game {
                    program: Program::App,
                    ..
                }
            )
        })
    }
}

delegate_dispatch!(State: [ExtIdleNotifierV1: ()] => IdleNotifierState<State>);
delegate_dispatch!(State: [ExtIdleNotificationV1: IdleNotificationUserData] => IdleNotifierState<State>);
delegate_dispatch!(State: [ZwpIdleInhibitManagerV1: ()] => IdleInhibitManagerState);
delegate_dispatch!(State: [ZwpIdleInhibitorV1: IdleInhibitorState] => IdleInhibitManagerState);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_keeps_the_console_awake_for_four_hours_without_an_input() {
        let hour = Duration::from_secs(60 * 60);
        assert_eq!(inhibition_left(Duration::ZERO), 4 * hour);
        assert_eq!(inhibition_left(3 * hour), hour);
        assert_eq!(inhibition_left(4 * hour), Duration::ZERO);
        assert_eq!(inhibition_left(9 * hour), Duration::ZERO);
    }
}
