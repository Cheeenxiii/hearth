//! The controllers that went while their players were in a game, and the dialog
//! about them (`docs/design/feedback.md`, "Controller lost during a game").

use std::collections::BTreeSet;

#[derive(Debug, Clone, Default, Hash)]
pub(super) struct LostControllers {
    /// The numbers of the players without a controller, whether the dialog
    /// tells about them or has yet to.
    missing: BTreeSet<u32>,
    dialog: Option<Dialog>,
}

#[derive(Debug, Clone, Hash)]
struct Dialog {
    players: BTreeSet<u32>,
    /// Whether it opened over the power menu; one that opens later is over it.
    over_power_menu: bool,
}

impl LostControllers {
    pub(super) fn went(&mut self, player: u32) {
        self.missing.insert(player);
    }

    /// A controller came, as `player`. A missing one may come back under
    /// another number, as the lowest that is free is given first, so any
    /// controller makes up for one. Returns whether the dialog closes, as
    /// nobody misses any.
    pub(super) fn came(&mut self, player: u32) -> bool {
        if !self.missing.remove(&player) {
            self.missing.pop_first();
        }
        self.dialog.take_if(|_| self.missing.is_empty()).is_some()
    }

    /// The dialog tells about every missing player, and opens if it was closed.
    /// Returns whether it tells about another one.
    pub(super) fn tell(&mut self, over_power_menu: bool) -> bool {
        if self.missing.is_empty() {
            return false;
        }
        let dialog = self.dialog.get_or_insert(Dialog {
            players: BTreeSet::new(),
            over_power_menu,
        });
        let tells_more = !self.missing.is_subset(&dialog.players);
        dialog.players.clone_from(&self.missing);
        tells_more
    }

    /// The game goes on without the players the dialog tells about; those it
    /// has yet to tell about still wait for it.
    pub(super) fn dismiss(&mut self) {
        if let Some(dialog) = self.dialog.take() {
            self.missing
                .retain(|player| !dialog.players.contains(player));
        }
    }

    /// The dialog closes unanswered.
    pub(super) fn close(&mut self) {
        self.dialog = None;
    }

    /// Nobody is missed any more. Returns the players the dialog never told
    /// about.
    pub(super) fn forget(&mut self) -> BTreeSet<u32> {
        self.dismiss();
        std::mem::take(&mut self.missing)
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

    /// The players the dialog tells about, in order; none while it is closed.
    pub(super) fn players(&self) -> impl Iterator<Item = u32> {
        self.dialog
            .iter()
            .flat_map(|dialog| dialog.players.iter().copied())
    }
}
