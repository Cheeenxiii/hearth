//! Ending a scan or an import from another thread.

use std::sync::atomic::{AtomicU8, Ordering};

/// Why a scan or an import ended early.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Interruption {
    /// The player stopped it.
    Stopped,
    /// The drive went away, as udisks2 reports it.
    DriveRemoved,
}

/// Shared between the thread running a scan or an import and the shell, which sets it.
/// The first interruption set is kept.
#[derive(Debug, Default)]
pub struct Interrupt(AtomicU8);

const RUNNING: u8 = 0;
const STOPPED: u8 = 1;
const DRIVE_REMOVED: u8 = 2;

impl Interrupt {
    pub fn new() -> Self {
        Self::default()
    }

    /// The player stopped the scan or the import.
    pub fn stop(&self) {
        self.set(STOPPED);
    }

    /// The drive being read was removed.
    pub fn drive_removed(&self) {
        self.set(DRIVE_REMOVED);
    }

    pub fn get(&self) -> Option<Interruption> {
        match self.0.load(Ordering::Acquire) {
            STOPPED => Some(Interruption::Stopped),
            DRIVE_REMOVED => Some(Interruption::DriveRemoved),
            _ => None,
        }
    }

    fn set(&self, value: u8) {
        // Only the first interruption counts: a stop after a removal is still a removal.
        let _ = self
            .0
            .compare_exchange(RUNNING, value, Ordering::AcqRel, Ordering::Acquire);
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
