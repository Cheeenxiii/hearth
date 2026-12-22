//! The connected controllers, as the compositor reports them (ADR 0023).
//!
//! The compositor's events describe one change at a time and close each
//! change with `controllers_done`; between two of them, two controllers may
//! hold the same player number. The events are gathered as they come and
//! the players published only on `Done`, so the view never shows a number
//! twice.

use std::collections::BTreeMap;

/// The `hearth_shell_v1` and `hearth_controller_v1` events the shell acts
/// on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControllerEvent {
    /// `hearth_shell_v1.controller`.
    Connected { id: u32 },
    /// `hearth_controller_v1.player`.
    Player { id: u32, number: u32 },
    /// `hearth_controller_v1.removed`.
    Removed { id: u32 },
    /// `hearth_shell_v1.controllers_done`.
    Done,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Controllers {
    /// Each connected controller's player number, by id, as the events
    /// received so far give it; `None` until its first `Player`.
    pending: BTreeMap<u32, Option<u32>>,
    /// The player numbers, in order, as of the last `Done`.
    players: Vec<u32>,
}

impl Controllers {
    pub fn apply(&mut self, event: ControllerEvent) {
        match event {
            ControllerEvent::Connected { id } => {
                self.pending.insert(id, None);
            }
            ControllerEvent::Player { id, number } => {
                if let Some(player) = self.pending.get_mut(&id) {
                    *player = Some(number);
                }
            }
            ControllerEvent::Removed { id } => {
                self.pending.remove(&id);
            }
            ControllerEvent::Done => {
                let mut players: Vec<u32> = self.pending.values().flatten().copied().collect();
                players.sort_unstable();
                self.players = players;
            }
        }
    }

    /// The player numbers of the connected controllers, in order.
    pub fn players(&self) -> &[u32] {
        &self.players
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_show_once_a_change_is_complete() {
        let mut controllers = Controllers::default();
        controllers.apply(ControllerEvent::Connected { id: 4 });
        controllers.apply(ControllerEvent::Player { id: 4, number: 1 });
        assert_eq!(controllers.players(), [] as [u32; 0]);
        controllers.apply(ControllerEvent::Done);
        assert_eq!(controllers.players(), [1]);

        controllers.apply(ControllerEvent::Connected { id: 7 });
        controllers.apply(ControllerEvent::Player { id: 7, number: 2 });
        controllers.apply(ControllerEvent::Done);
        assert_eq!(controllers.players(), [1, 2]);
    }

    #[test]
    fn a_removal_and_its_renumbering_show_together() {
        let mut controllers = Controllers::default();
        for (id, number) in [(1, 1), (2, 2), (3, 3)] {
            controllers.apply(ControllerEvent::Connected { id });
            controllers.apply(ControllerEvent::Player { id, number });
        }
        controllers.apply(ControllerEvent::Done);
        controllers.apply(ControllerEvent::Removed { id: 1 });
        controllers.apply(ControllerEvent::Player { id: 2, number: 1 });
        assert_eq!(controllers.players(), [1, 2, 3]);
        controllers.apply(ControllerEvent::Player { id: 3, number: 2 });
        controllers.apply(ControllerEvent::Done);
        assert_eq!(controllers.players(), [1, 2]);
    }

    #[test]
    fn a_number_freed_during_a_game_stays_free() {
        let mut controllers = Controllers::default();
        for (id, number) in [(1, 1), (2, 2)] {
            controllers.apply(ControllerEvent::Connected { id });
            controllers.apply(ControllerEvent::Player { id, number });
        }
        controllers.apply(ControllerEvent::Done);
        controllers.apply(ControllerEvent::Removed { id: 1 });
        controllers.apply(ControllerEvent::Done);
        assert_eq!(controllers.players(), [2]);
    }

    #[test]
    fn events_for_an_unknown_controller_change_nothing() {
        let mut controllers = Controllers::default();
        controllers.apply(ControllerEvent::Player { id: 9, number: 1 });
        controllers.apply(ControllerEvent::Removed { id: 9 });
        controllers.apply(ControllerEvent::Done);
        assert_eq!(controllers.players(), [] as [u32; 0]);
    }
}
