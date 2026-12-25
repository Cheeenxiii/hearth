//! Integration with the systemd service manager.
//!
//! The compositor runs as `hearth-compositor.service` (`Type=notify`). It
//! reports readiness once every output shows its first frame and the
//! Wayland socket listens, and pings the watchdog while the main loop runs and
//! no output is stalled, so a stalled loop or a stuck display gets the
//! compositor restarted. A ping due during a stall goes out as soon as the
//! stall ends: a machine that stood still for a moment, or a display unplugged
//! in the middle of a frame, does not cost the session.

use sd_notify::NotifyState;
use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};

use crate::state::State;

#[derive(Debug, Default)]
pub struct Service {
    ready: bool,
    /// Whether a watchdog ping is due.
    ping_due: bool,
}

impl Service {
    /// Starts the watchdog pings when the unit sets `WatchdogSec=`.
    pub fn start(loop_handle: &LoopHandle<'static, State>) -> anyhow::Result<Service> {
        if let Some(timeout) = sd_notify::watchdog_enabled() {
            let interval = timeout / 2;
            loop_handle
                .insert_source(Timer::from_duration(interval), move |_, _, state| {
                    state.hearth.watchdog_ping_due();
                    TimeoutAction::ToDuration(interval)
                })
                .map_err(|e| e.error)?;
            tracing::info!(?interval, "watchdog enabled");
        }
        Ok(Service::default())
    }

    /// Reports readiness, once.
    pub fn ready(&mut self) {
        if !self.ready {
            self.ready = true;
            notify(NotifyState::Ready);
            tracing::info!("ready");
        }
    }

    /// Records that a watchdog ping is due.
    pub fn ping_due(&mut self) {
        self.ping_due = true;
    }

    /// Pings the watchdog if a ping is due, unless an output is `stalled`.
    pub fn ping_if_due(&mut self, stalled: bool) {
        if self.take_ping(stalled) {
            notify(NotifyState::Watchdog);
        }
    }

    fn take_ping(&mut self, stalled: bool) -> bool {
        !stalled && std::mem::take(&mut self.ping_due)
    }

    pub fn is_ready(&self) -> bool {
        self.ready
    }

    pub fn stopping(&self) {
        notify(NotifyState::Stopping);
    }
}

/// Sends a notification; a no-op when no service manager listens.
fn notify(state: NotifyState) {
    if let Err(error) = sd_notify::notify(&[state]) {
        tracing::error!(%error, "cannot notify the service manager");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ping_due_during_a_stall_goes_out_once_when_it_ends() {
        let mut service = Service::default();
        assert!(!service.take_ping(false), "no ping is due yet");
        service.ping_due();
        assert!(!service.take_ping(true));
        service.ping_due();
        assert!(!service.take_ping(true));
        assert!(service.take_ping(false));
        assert!(!service.take_ping(false), "the ping went out");
    }
}
