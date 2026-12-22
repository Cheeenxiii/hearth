//! The options panel of a game, and the details page it opens
//! (`docs/design/content.md`, "Game options" and "Game details").

use super::{Direction, step_in};

/// An entry of the panel, in its order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GameOption {
    /// Resumes the game when it is the suspended one.
    Play,
    Details,
    /// Shows while the game is the suspended one.
    Close,
}

/// The panel of `game`, from its opening until it closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Options {
    pub game: usize,
    pub focus: GameOption,
    /// Whether the details page is open over the panel.
    pub details: bool,
}

impl Options {
    pub(super) fn new(game: usize) -> Self {
        Self {
            game,
            focus: GameOption::Play,
            details: false,
        }
    }

    pub(super) fn entries(suspended: bool) -> Vec<GameOption> {
        let mut entries = vec![GameOption::Play, GameOption::Details];
        entries.extend(suspended.then_some(GameOption::Close));
        entries
    }

    /// Moves up or down the panel; false at an end.
    pub(super) fn move_focus(&mut self, direction: Direction, suspended: bool) -> bool {
        step_in(&Self::entries(suspended), Some(self.focus), direction)
            .inspect(|&entry| self.focus = entry)
            .is_some()
    }

    /// Focus leaves Close with the game, for the entry before it.
    pub(super) fn settle(&mut self, suspended: bool) {
        if !suspended {
            self.focus = self.focus.min(GameOption::Details);
        }
    }
}
