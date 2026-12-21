//! Player slot assignment.

/// Maps player slots to the gamepads that hold them.
///
/// A gamepad takes the lowest free slot. Slots are never compacted, so a
/// player keeps their number while others come and go, and a freed slot goes
/// to the next gamepad that appears.
#[derive(Debug)]
pub struct Slots<K> {
    slots: Vec<Option<K>>,
}

impl<K: Copy + PartialEq> Slots<K> {
    /// No slot is taken.
    pub fn new() -> Self {
        Self { slots: Vec::new() }
    }

    /// Gives `key` the lowest free slot and returns its index.
    pub fn assign(&mut self, key: K) -> usize {
        if let Some(index) = self.slots.iter().position(Option::is_none) {
            self.slots[index] = Some(key);
            index
        } else {
            self.slots.push(Some(key));
            self.slots.len() - 1
        }
    }

    /// Frees the slot held by `key` and returns its index.
    pub fn release(&mut self, key: K) -> Option<usize> {
        let index = self.slots.iter().position(|slot| *slot == Some(key))?;
        self.slots[index] = None;
        while self.slots.last() == Some(&None) {
            self.slots.pop();
        }
        Some(index)
    }

    /// The holder of slot `index`, if any.
    pub fn holder(&self, index: usize) -> Option<K> {
        self.slots.get(index).copied().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_follow_connection_order() {
        let mut slots = Slots::new();
        assert_eq!(slots.assign(10), 0);
        assert_eq!(slots.assign(11), 1);
        assert_eq!(slots.assign(12), 2);
        assert_eq!(slots.holder(0), Some(10));
        assert_eq!(slots.holder(2), Some(12));
        assert_eq!(slots.holder(3), None);
    }

    #[test]
    fn freed_slot_goes_to_the_next_gamepad() {
        let mut slots = Slots::new();
        slots.assign(1);
        slots.assign(2);
        slots.assign(3);
        assert_eq!(slots.release(2), Some(1));
        assert_eq!(slots.holder(1), None);
        assert_eq!(slots.holder(2), Some(3), "other players keep their slot");
        assert_eq!(slots.assign(4), 1);
        assert_eq!(slots.assign(5), 3);
    }

    #[test]
    fn first_player_leaving_promotes_nobody() {
        let mut slots = Slots::new();
        slots.assign(1);
        slots.assign(2);
        assert_eq!(slots.release(1), Some(0));
        assert_eq!(slots.holder(0), None);
        assert_eq!(slots.holder(1), Some(2));
        assert_eq!(slots.assign(3), 0);
    }

    #[test]
    fn releasing_an_unknown_gamepad_does_nothing() {
        let mut slots = Slots::new();
        slots.assign(1);
        assert_eq!(slots.release(9), None);
        assert_eq!(slots.holder(0), Some(1));
    }
}
