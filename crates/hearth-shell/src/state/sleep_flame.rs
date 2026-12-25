//! The flame of the logo around a sleep: it calms down before the displays turn
//! off, and rises before the picture comes back (`docs/design/lifecycle.md`,
//! "Sleep and wake").

/// How long the flame takes to calm down, and to rise.
pub(super) const FLAME_MS: u64 = 500;

/// What the flame does over the picture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum FlamePhase {
    /// It does not show.
    #[default]
    Out,
    Calms,
    /// Asleep, the displays off or about to be.
    Embers,
    Rises,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct SleepFlame {
    phase: FlamePhase,
    /// When it has calmed down or risen.
    due_ms: Option<u64>,
}

impl SleepFlame {
    pub(super) fn phase(self) -> FlamePhase {
        self.phase
    }

    pub(super) fn next_deadline_ms(self) -> Option<u64> {
        self.due_ms
    }

    /// Whether the picture under it waits.
    pub(super) fn is_moving(self) -> bool {
        self.due_ms.is_some()
    }

    /// The console goes to sleep; `seen` while its displays are lit.
    pub(super) fn sleep(&mut self, now_ms: u64, seen: bool) {
        *self = if seen {
            Self {
                phase: FlamePhase::Calms,
                due_ms: Some(now_ms + FLAME_MS),
            }
        } else {
            Self {
                phase: FlamePhase::Embers,
                due_ms: None,
            }
        };
    }

    /// The console wakes: a flame that a sleep left rises.
    pub(super) fn wake(&mut self, now_ms: u64) {
        if self.phase != FlamePhase::Out {
            *self = Self {
                phase: FlamePhase::Rises,
                due_ms: Some(now_ms + FLAME_MS),
            };
        }
    }

    pub(super) fn put_out(&mut self) {
        *self = Self::default();
    }

    /// Returns whether it has just calmed down: the displays turn off.
    pub(super) fn tick(&mut self, now_ms: u64) -> bool {
        if self.due_ms.take_if(|due| now_ms >= *due).is_none() {
            return false;
        }
        let calmed = self.phase == FlamePhase::Calms;
        self.phase = if calmed {
            FlamePhase::Embers
        } else {
            FlamePhase::Out
        };
        calmed
    }
}
