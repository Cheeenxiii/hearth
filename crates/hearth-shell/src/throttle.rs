//! Holds back what comes more often than it is worth telling.

use std::time::{Duration, Instant};

/// Between two reports of how far something is.
pub const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// Ready at most once per interval, and at first.
pub struct Throttle {
    interval: Duration,
    last: Option<Instant>,
}

impl Throttle {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            last: None,
        }
    }

    pub fn ready(&mut self) -> bool {
        let ready = self.last.is_none_or(|last| last.elapsed() >= self.interval);
        if ready {
            self.last = Some(Instant::now());
        }
        ready
    }
}
