//! Integration with the systemd service manager.
//!
//! The compositor runs as `hearth-compositor.service` (`Type=notify`). It
//! reports readiness once every output shows its first frame and the
//! Wayland socket listens, and pings the watchdog only while the main loop
//! runs and every submitted frame reaches its output in time, so a stalled
//! loop or a stuck display gets the compositor restarted.

use sd_notify::NotifyState;
use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};

use crate::state::State;

#[derive(Debug, Default)]
pub struct Service {
    ready: bool,
}

impl Service {
    /// Starts the watchdog pings when the unit sets `WatchdogSec=`.
    pub fn start(loop_handle: &LoopHandle<'static, State>) -> anyhow::Result<Service> {
        if let Some(timeout) = sd_notify::watchdog_enabled() {
            let interval = timeout / 2;
            loop_handle
                .insert_source(Timer::from_duration(interval), move |_, _, state| {
                    if let Some(output) = state.hearth.stalled_output() {
                        tracing::error!(
                            output = output.name(),
                            "a frame has not reached its output; withholding the watchdog ping"
                        );
                    } else {
                        notify(NotifyState::Watchdog);
                    }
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
