//! The controllers that went while their players were in a game, and the dialog
//! about them (`docs/design/feedback.md`, "Controller lost during a game").

#[derive(Debug, Clone, Default, Hash)]
pub(super) struct LostControllers {
    /// The numbers of their players, in order.
    players: Vec<u32>,
    dialog: Option<Dialog>,
}

#[derive(Debug, Clone, Copy, Hash)]
struct Dialog {
    /// Whether it opened over the power menu; one that opens later is over it.
    over_power_menu: bool,
}

impl LostControllers {
    pub(super) fn add(&mut self, player: u32) {
        if let Err(place) = self.players.binary_search(&player) {
            self.players.insert(place, player);
        }
    }

    /// A controller takes the place of `player` again. Returns whether the
    /// dialog closes with it.
    pub(super) fn returned(&mut self, player: u32) -> bool {
        self.players.retain(|&lost| lost != player);
        self.players.is_empty() && self.close()
    }

    /// Opens the dialog if a player waits for it. Returns whether it opens.
    pub(super) fn open(&mut self, over_power_menu: bool) -> bool {
        let opens = self.dialog.is_none() && !self.players.is_empty();
        if opens {
            self.dialog = Some(Dialog { over_power_menu });
        }
        opens
    }

    /// The game goes on without them. Returns whether the dialog was open.
    pub(super) fn close(&mut self) -> bool {
        self.players.clear();
        self.dialog.take().is_some()
    }

    pub(super) fn is_open(&self) -> bool {
        self.dialog.is_some()
    }

    pub(super) fn is_over_power_menu(&self) -> bool {
        self.dialog.is_some_and(|dialog| dialog.over_power_menu)
    }

    /// The players the dialog tells about; none while it is closed.
    pub(super) fn players(&self) -> &[u32] {
        self.dialog.map_or(&[], |_| &self.players)
    }
}
