//! The panels over home: the options of a game, with the details page they open
//! (`docs/design/content.md`, "Game options" and "Game details").

use super::{Direction, SortRow, step_in};

/// An entry of the panel, in its order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GameOption {
    /// Resumes the game when it is the suspended one.
    Play,
    Details,
    /// Shows while the game is the suspended one.
    Close,
    /// Shows while no unit of the game runs.
    Remove,
}

/// A panel over home; one at a time is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Panel {
    Options(Options),
    /// "Sort and filter", over the library.
    Sort {
        focus: SortRow,
        /// The game that had the focus of the library when the panel opened.
        opener: Option<usize>,
    },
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

    /// Moves up or down `entries`, those of the panel; false at an end.
    pub(super) fn move_focus(&mut self, direction: Direction, entries: &[GameOption]) -> bool {
        step_in(entries, Some(self.focus), direction)
            .inspect(|&entry| self.focus = entry)
            .is_some()
    }

    /// Focus leaves an entry that is not one of `entries` any more, those of
    /// the panel, for Game details.
    pub(super) fn settle(&mut self, entries: &[GameOption]) {
        if !entries.contains(&self.focus) {
            self.focus = GameOption::Details;
        }
    }
}
