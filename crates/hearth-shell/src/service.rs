//! Integration with the systemd service manager.
//!
//! The shell runs as `hearth-shell.service` (`Type=notify`). It reports
//! readiness once the first frame that shows the first screen is committed,
//! and pings the watchdog from a timer of the Qt event loop, so a hung event
//! loop gets the shell restarted.

use std::time::Duration;

use sd_notify::NotifyState;

/// The interval of the watchdog pings in milliseconds, when the unit sets
/// `WatchdogSec=`.
pub fn watchdog_interval_ms() -> Option<i32> {
    sd_notify::watchdog_enabled().map(ping_interval_ms)
}

/// Half the watchdog timeout, at least one millisecond.
fn ping_interval_ms(timeout: Duration) -> i32 {
    i32::try_from((timeout / 2).as_millis())
        .unwrap_or(i32::MAX)
        .max(1)
}

/// Called by the controller on the first frame of the first screen.
pub fn notify_ready() {
    notify(NotifyState::Ready);
    tracing::info!("ready");
}

/// Called by the host's watchdog timer.
pub fn notify_watchdog() {
    notify(NotifyState::Watchdog);
}

/// Sends a notification; a no-op when no service manager listens.
fn notify(state: NotifyState<'_>) {
    if let Err(error) = sd_notify::notify(&[state]) {
        tracing::error!(%error, "cannot notify the service manager");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pings_at_half_the_timeout() {
        assert_eq!(ping_interval_ms(Duration::from_secs(5)), 2500);
        assert_eq!(ping_interval_ms(Duration::from_micros(3_001_999)), 1500);
    }

    #[test]
    fn a_tiny_timeout_still_waits_between_pings() {
        assert_eq!(ping_interval_ms(Duration::from_micros(1)), 1);
        assert_eq!(ping_interval_ms(Duration::ZERO), 1);
    }

    #[test]
    fn a_huge_timeout_fits_a_qt_timer() {
        assert_eq!(ping_interval_ms(Duration::from_secs(u64::MAX)), i32::MAX);
    }
}
