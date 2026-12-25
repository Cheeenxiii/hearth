//! The moves of the focus (`docs/design/interaction.md`).

/// A held direction or level key repeats after `REPEAT_DELAY_MS`, then every
/// `REPEAT_INTERVAL_MS`, and every `REPEAT_FAST_INTERVAL_MS` once held for
/// `REPEAT_FAST_AFTER_MS`.
pub const REPEAT_DELAY_MS: u64 = 400;
pub const REPEAT_INTERVAL_MS: u64 = 80;
pub const REPEAT_FAST_AFTER_MS: u64 = 1000;
pub const REPEAT_FAST_INTERVAL_MS: u64 = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    /// Left or right.
    pub fn is_across(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

/// When something held repeats, on the curve of the `REPEAT_*` constants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Repeat {
    pressed_ms: u64,
    next_ms: u64,
}

impl Repeat {
    pub fn pressed(now_ms: u64) -> Self {
        Self {
            pressed_ms: now_ms,
            next_ms: now_ms + REPEAT_DELAY_MS,
        }
    }

    /// When it repeats next.
    pub fn next_ms(&self) -> u64 {
        self.next_ms
    }

    /// Whether to repeat now, which sets the time of the next one. True at
    /// most once per tick: a stall does not queue the missed repeats.
    pub fn due(&mut self, now_ms: u64) -> bool {
        if now_ms < self.next_ms {
            return false;
        }
        let interval = if now_ms.saturating_sub(self.pressed_ms) >= REPEAT_FAST_AFTER_MS {
            REPEAT_FAST_INTERVAL_MS
        } else {
            REPEAT_INTERVAL_MS
        };
        self.next_ms = now_ms + interval;
        true
    }
}
