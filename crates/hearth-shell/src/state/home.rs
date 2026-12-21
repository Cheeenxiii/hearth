//! Focus on the home screen: the recent row, the system row and the library
//! grid.

use super::Direction;

/// Games in the recent row, the suspended one included; the Library tile
/// follows them.
pub const RECENT_GAMES: usize = 11;

/// Which part of home shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HomeView {
    #[default]
    Recent,
    Library,
}

/// The row of home's recent view that has the focus.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HomeRow {
    /// The recent games and the Library tile.
    #[default]
    Games,
    /// The system buttons.
    System,
}

/// A round button of the system row. Import and Settings join the row with
/// their screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemButton {
    Library,
}

/// The system row, in order.
pub const SYSTEM_BUTTONS: [SystemButton; 1] = [SystemButton::Library];

/// The focus of each home container. Each one keeps its focus while the
/// other shows, so that returning to it restores it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Home {
    pub view: HomeView,
    pub row: HomeRow,
    /// A position in the recent row; the row's length is the Library tile.
    pub recent_focus: usize,
    /// A position in [`SYSTEM_BUTTONS`].
    pub system_focus: usize,
    /// A position in the library.
    pub library_focus: usize,
    /// Columns of the library grid, as the view lays it out.
    pub columns: usize,
}

impl Home {
    /// Shows the recent row with `focus` focused.
    pub fn show_recent(&mut self, focus: usize) {
        self.view = HomeView::Recent;
        self.row = HomeRow::Games;
        self.recent_focus = focus;
    }

    /// The focused system button, while the system row has the focus.
    pub fn system_button(&self) -> Option<SystemButton> {
        match self.row {
            HomeRow::Games => None,
            HomeRow::System => SYSTEM_BUTTONS.get(self.system_focus).copied(),
        }
    }

    /// Moves in the recent view: along the recent row of `games` games and
    /// the Library tile, or along the system row under it; false at an
    /// edge. Each row keeps its focus while the other has it.
    pub fn move_recent(&mut self, direction: Direction, games: usize) -> bool {
        match (self.row, direction) {
            (HomeRow::Games, Direction::Down) => {
                self.row = HomeRow::System;
                true
            }
            (HomeRow::System, Direction::Up) => {
                self.row = HomeRow::Games;
                true
            }
            (HomeRow::Games, Direction::Left | Direction::Right) => {
                let focus = step(self.recent_focus, direction, games + 1);
                focus.inspect(|&focus| self.recent_focus = focus).is_some()
            }
            (HomeRow::System, Direction::Left | Direction::Right) => {
                let focus = step(self.system_focus, direction, SYSTEM_BUTTONS.len());
                focus.inspect(|&focus| self.system_focus = focus).is_some()
            }
            (HomeRow::Games, Direction::Up) | (HomeRow::System, Direction::Down) => false,
        }
    }

    /// Moves in the grid of a library of `len` games; false at an edge. Up
    /// and down keep the column; down from a column with no game in the last
    /// row goes to the last game.
    pub fn move_library(&mut self, direction: Direction, len: usize) -> bool {
        let Some(last) = len.checked_sub(1) else {
            return false;
        };
        let columns = self.columns.max(1);
        let focus = self.library_focus;
        let column = focus % columns;
        let next = match direction {
            Direction::Left if column > 0 => Some(focus - 1),
            Direction::Right if column + 1 < columns && focus < last => Some(focus + 1),
            Direction::Up => focus.checked_sub(columns),
            Direction::Down if focus / columns < last / columns => {
                Some((focus + columns).min(last))
            }
            _ => None,
        };
        next.inspect(|&focus| self.library_focus = focus).is_some()
    }

    /// Keeps both focuses on an existing element after the row or the
    /// library changed length.
    pub fn clamp(&mut self, recent_games: usize, library_len: usize) {
        self.recent_focus = self.recent_focus.min(recent_games);
        self.library_focus = self.library_focus.min(library_len.saturating_sub(1));
    }
}

/// The position next to `focus` in a row of `len` elements, if any.
fn step(focus: usize, direction: Direction, len: usize) -> Option<usize> {
    match direction {
        Direction::Left => focus.checked_sub(1),
        Direction::Right => Some(focus + 1).filter(|&next| next < len),
        Direction::Up | Direction::Down => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recent_row_ends_on_the_library_tile() {
        let mut home = Home::default();
        assert!(!home.move_recent(Direction::Left, 3));
        assert!(!home.move_recent(Direction::Up, 3));
        for _ in 0..3 {
            assert!(home.move_recent(Direction::Right, 3));
        }
        assert_eq!(home.recent_focus, 3, "the Library tile");
        assert!(!home.move_recent(Direction::Right, 3));
    }

    #[test]
    fn the_system_row_lies_under_the_recent_row_and_each_keeps_its_focus() {
        let mut home = Home::default();
        assert!(home.move_recent(Direction::Right, 3));
        assert_eq!(home.system_button(), None);
        assert!(home.move_recent(Direction::Down, 3));
        assert_eq!(home.system_button(), Some(SystemButton::Library));
        assert!(!home.move_recent(Direction::Down, 3));
        assert!(!home.move_recent(Direction::Left, 3));
        assert!(!home.move_recent(Direction::Right, 3));
        assert!(home.move_recent(Direction::Up, 3));
        assert_eq!((home.row, home.recent_focus), (HomeRow::Games, 1));
    }

    #[test]
    fn the_grid_keeps_the_column_and_never_wraps() {
        let mut home = Home {
            columns: 6,
            ..Home::default()
        };
        assert!(!home.move_library(Direction::Left, 14));
        assert!(!home.move_library(Direction::Up, 14));
        for _ in 0..5 {
            assert!(home.move_library(Direction::Right, 14));
        }
        assert!(!home.move_library(Direction::Right, 14), "no wrap to row 2");
        assert_eq!(home.library_focus, 5);
        assert!(home.move_library(Direction::Down, 14));
        assert_eq!(home.library_focus, 11);
        assert!(home.move_library(Direction::Down, 14));
        assert_eq!(
            home.library_focus, 13,
            "down onto a partial last row lands on its last game"
        );
        assert!(!home.move_library(Direction::Down, 14));
        assert!(home.move_library(Direction::Up, 14));
        assert_eq!(home.library_focus, 7);
    }

    #[test]
    fn an_empty_library_has_no_focus_to_move() {
        let mut home = Home::default();
        for direction in [
            Direction::Up,
            Direction::Down,
            Direction::Left,
            Direction::Right,
        ] {
            assert!(!home.move_library(direction, 0));
        }
    }
}
