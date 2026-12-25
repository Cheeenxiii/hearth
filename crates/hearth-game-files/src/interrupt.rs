//! Ending a scan or an import from another thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Why a scan or an import ended early.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Interruption {
    /// The player stopped it.
    Stopped,
    /// The drive went away, as udisks2 reports it.
    DriveRemoved,
}

/// How long a scan or an import that failed to read the drive waits to be told that the
/// drive went: the kernel fails the reads before udisks2 reports the removal.
pub const REMOVAL_REPORTED_WITHIN: Duration = Duration::from_secs(2);

/// Shared between the thread running a scan or an import and the shell, which sets it.
/// The first interruption set is kept: a stop after a removal is still a removal.
#[derive(Debug, Default)]
pub struct Interrupt {
    interruption: Mutex<Option<Interruption>>,
    stopped: AtomicBool,
    set: Condvar,
}

impl Interrupt {
    pub fn new() -> Self {
        Self::default()
    }

    /// The player stopped the scan or the import.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.set(Interruption::Stopped);
    }

    /// The drive being read was removed.
    pub fn drive_removed(&self) {
        self.set(Interruption::DriveRemoved);
    }

    pub fn get(&self) -> Option<Interruption> {
        *lock(&self.interruption)
    }

    /// Whether the player stopped it, for work that needs the drive no longer.
    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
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

fn lock(interruption: &Mutex<Option<Interruption>>) -> MutexGuard<'_, Option<Interruption>> {
    interruption.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_interruption_is_kept() {
        let interrupt = Interrupt::new();
        assert_eq!(interrupt.get(), None);
        interrupt.drive_removed();
        assert!(!interrupt.is_stopped());
        interrupt.stop();
        assert!(interrupt.is_stopped());
        assert_eq!(interrupt.get(), Some(Interruption::DriveRemoved));
    }
}
