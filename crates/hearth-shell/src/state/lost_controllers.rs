//! The controllers that went while their players were in a game, and the dialog
//! about them (`docs/design/feedback.md`, "Controller lost during a game").

use std::collections::BTreeSet;

#[derive(Debug, Clone, Default, Hash)]
pub(super) struct LostControllers {
    /// The numbers of the players that no controller has, whether the dialog
    /// tells about them or has yet to.
    missing: BTreeSet<u32>,
    dialog: Option<Dialog>,
}

#[derive(Debug, Clone, Hash)]
struct Dialog {
    /// In order; never empty.
    players: Vec<u32>,
    /// Whether it opened over the power menu; one that opens later is over it.
    over_power_menu: bool,
}

impl LostControllers {
    pub(super) fn add(&mut self, player: u32) {
        self.missing.insert(player);
    }

    /// Only the players of `present` have a controller now. Returns whether the
    /// dialog closes, as those it told about are all back.
    pub(super) fn follow(&mut self, present: impl Iterator<Item = u32>) -> bool {
        for player in present {
            self.missing.remove(&player);
        }
        if let Some(dialog) = &mut self.dialog {
            dialog
                .players
                .retain(|player| self.missing.contains(player));
        }
        self.dialog
            .take_if(|dialog| dialog.players.is_empty())
            .is_some()
    }

    /// The dialog tells about every missing player, and opens if it was closed.
    /// Returns whether it says something new.
    pub(super) fn tell(&mut self, over_power_menu: bool) -> bool {
        let told = self.players().len();
        if self.missing.len() == told {
            return false;
        }
        let players = self.missing.iter().copied().collect();
        match &mut self.dialog {
            Some(dialog) => dialog.players = players,
            None => {
                self.dialog = Some(Dialog {
                    players,
                    over_power_menu,
                });
            }
        }
        true
    }

    /// The game goes on without the players the dialog tells about; those it
    /// has yet to tell about still wait for it.
    pub(super) fn dismiss(&mut self) {
        for player in self.dialog.take().into_iter().flat_map(|it| it.players) {
            self.missing.remove(&player);
        }
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn is_open(&self) -> bool {
        self.dialog.is_some()
    }

    pub(super) fn is_over_power_menu(&self) -> bool {
        self.dialog
            .as_ref()
            .is_some_and(|dialog| dialog.over_power_menu)
    }

    /// Whether players miss a controller, told or not.
    pub(super) fn any(&self) -> bool {
        !self.missing.is_empty()
    }

    /// The players the dialog tells about; none while it is closed.
    pub(super) fn players(&self) -> &[u32] {
        self.dialog.as_ref().map_or(&[], |dialog| &dialog.players)
    }
}
