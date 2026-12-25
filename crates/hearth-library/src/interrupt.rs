//! Ending a scan, an import or a copy from another thread.

use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use crate::library::lock;

/// Why it ended early.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Interruption {
    /// The player stopped it.
    Stopped,
    /// The drive went away, as udisks2 reports it.
    DriveRemoved,
}

/// How long what failed to read or write a drive waits to be told that the
/// drive went: the kernel fails the reads before udisks2 reports the removal.
pub const REMOVAL_REPORTED_WITHIN: Duration = Duration::from_secs(2);

/// Shared between the thread that works and the shell, which sets it.
/// The first interruption set is kept: a stop after a removal is still a removal.
#[derive(Debug, Default)]
pub struct Interrupt {
    interruption: Mutex<Option<Interruption>>,
    set: Condvar,
}

impl Interrupt {
    pub fn new() -> Self {
        Self::default()
    }

    /// The player stopped the work.
    pub fn stop(&self) {
        self.set(Interruption::Stopped);
    }

    /// The drive being read or written was removed.
    pub fn drive_removed(&self) {
        self.set(Interruption::DriveRemoved);
    }

    pub fn get(&self) -> Option<Interruption> {
        *lock(&self.interruption)
    }

    /// Waits at most `limit` for an interruption.
    pub fn wait(&self, limit: Duration) -> Option<Interruption> {
        let interruption = lock(&self.interruption);
        let (interruption, _) = self
            .set
            .wait_timeout_while(interruption, limit, |interruption| interruption.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        *interruption
    }

    fn set(&self, interruption: Interruption) {
        lock(&self.interruption).get_or_insert(interruption);
        self.set.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_interruption_is_kept() {
        let interrupt = Interrupt::new();
        assert_eq!(interrupt.get(), None);
        interrupt.drive_removed();
        interrupt.stop();
        assert_eq!(interrupt.get(), Some(Interruption::DriveRemoved));
    }
}
