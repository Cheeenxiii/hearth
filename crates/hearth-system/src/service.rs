//! Integration with the systemd service manager.
//!
//! The shell and the recovery client run as units of `Type=notify`. Each
//! reports readiness, and pings the watchdog from a timer of the Qt event
//! loop, so a hung event loop gets the program restarted.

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

/// Reports readiness, once what the program is for is up.
pub fn notify_ready() {
    notify(NotifyState::Ready);
    tracing::info!("ready");
}

/// Tells that the program is about to end by itself, so that the service manager starts it
/// again for what is asked from now on.
pub fn notify_stopping() {
    notify(NotifyState::Stopping);
}

/// Pings the watchdog.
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
