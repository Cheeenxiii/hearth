//! The library: which games its grid shows and in which order, its focus,
//! and its panel (`docs/design/content.md`, "Sort and filter").

use hearth_games::SystemId;
use serde::{Deserialize, Serialize};

use super::Direction;
use crate::library::Library;

/// The systems, in the alphabetical order of the names the interface gives
/// them.
const SYSTEMS: [SystemId; SystemId::ALL.len()] = [
    SystemId::Gba,
    SystemId::Md,
    SystemId::Nes,
    SystemId::N3ds,
    SystemId::Nds,
    SystemId::Ps1,
    SystemId::Snes,
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sort {
    /// As the recent row: a game never played counts from the time it was
    /// added.
    #[default]
    LastPlayed,
    Name,
    /// The longest first.
    PlayTime,
}

/// The games shown: those that pass every filter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Filter {
    /// Only the games never played.
    pub never_played: bool,
    /// Only the games of this system.
    pub system: Option<SystemId>,
}

/// A row of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortRow {
    Sort(Sort),
    NeverPlayed,
    /// The games of one system, or of all.
    System(Option<SystemId>),
    Reset,
}

impl SortRow {
    /// The row that has the focus each time the panel opens.
    pub const FIRST: Self = Self::Sort(Sort::LastPlayed);
}

/// The grid of the library. It keeps its games and its order while the
/// library shows, whatever is played meanwhile, so that no tile moves under
/// the player.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Grid {
    sort: Sort,
    filter: Filter,
    /// The games shown, in order.
    games: Vec<usize>,
    /// The position of the focused game.
    focus: usize,
    /// Columns of the grid, and the rows that show whole, as the view lays
    /// it out.
    columns: usize,
    rows: usize,
}

impl Grid {
    pub fn new(library: &Library, sort: Sort) -> Self {
        let mut grid = Self {
            sort,
            ..Self::default()
        };
        grid.refresh(library);
        grid
    }

    pub fn sort(&self) -> Sort {
        self.sort
    }

    pub fn filter(&self) -> Filter {
        self.filter
    }

    pub fn games(&self) -> &[usize] {
        &self.games
    }

    pub fn focus(&self) -> usize {
        self.focus
    }

    /// The focused game; none when the grid shows no game.
    pub fn focused(&self) -> Option<usize> {
        self.games.get(self.focus).copied()
    }

    pub(super) fn lay_out(&mut self, columns: usize, rows: usize) {
        self.columns = columns;
        self.rows = rows;
    }

    /// The systems to choose from; none when all the games are of one.
    fn systems(library: &Library) -> Vec<SystemId> {
        let mut systems = SYSTEMS.to_vec();
        systems.retain(|&system| library.has_system(system));
        if systems.len() < 2 {
            systems.clear();
        }
        systems
    }

    /// The rows of the panel, in order.
    pub fn panel_rows(&self, library: &Library) -> Vec<SortRow> {
        let mut rows = vec![
            SortRow::Sort(Sort::LastPlayed),
            SortRow::Sort(Sort::Name),
            SortRow::Sort(Sort::PlayTime),
            SortRow::NeverPlayed,
        ];
        let systems = Self::systems(library);
        if !systems.is_empty() {
            rows.push(SortRow::System(None));
            let systems = systems.into_iter().map(Some);
            rows.extend(systems.map(SortRow::System));
        }
        if (self.sort, self.filter) != Default::default() {
            rows.push(SortRow::Reset);
        }
        rows
    }

    /// Whether the value of a row is the one chosen, or is on.
    pub fn is_chosen(&self, row: SortRow) -> bool {
        match row {
            SortRow::Sort(sort) => self.sort == sort,
            SortRow::NeverPlayed => self.filter.never_played,
            SortRow::System(system) => self.filter.system == system,
            SortRow::Reset => false,
        }
    }

    /// Applies a row of the panel, which opened with the focus on `opener`: the
    /// focus is there as long as it shows, on the first game otherwise. Returns
    /// whether the sort changed.
    pub(super) fn choose(
        &mut self,
        row: SortRow,
        opener: Option<usize>,
        library: &Library,
    ) -> bool {
        let sort = self.sort;
        match row {
            SortRow::Sort(sort) => self.sort = sort,
            SortRow::NeverPlayed => self.filter.never_played = !self.filter.never_played,
            SortRow::System(system) => self.filter.system = system,
            SortRow::Reset => (self.sort, self.filter) = Default::default(),
        }
        self.refresh(library);
        self.focus = self
            .games
            .iter()
            .position(|&game| Some(game) == opener)
            .unwrap_or(0);
        self.sort != sort
    }

    /// Opens on the first tile, with every game: leaving the library
    /// discards its focus and its filters.
    pub(super) fn open(&mut self, library: &Library) {
        self.filter = Filter::default();
        self.refresh(library);
        self.focus = 0;
    }

    /// Lists the games again. The focus stays on its game, or goes to the one
    /// that takes its place. The filter of a system that has no choice left
    /// goes.
    pub(super) fn refresh(&mut self, library: &Library) {
        let systems = Self::systems(library);
        self.filter.system = self.filter.system.filter(|system| systems.contains(system));
        let focused = self.focused();
        self.games = match self.sort {
            Sort::LastPlayed => library.by_activity(),
            Sort::Name => library.rows().to_vec(),
            Sort::PlayTime => library.by_play_time(),
        };
        let Filter {
            never_played,
            system,
        } = self.filter;
        self.games.retain(|&game| {
            library.get(game).is_some_and(|game| {
                !(never_played && game.last_played.is_some())
                    && system.is_none_or(|system| game.system == system)
            })
        });
        self.focus = focused
            .and_then(|focused| self.games.iter().position(|&game| game == focused))
            .unwrap_or_else(|| self.focus.min(self.games.len().saturating_sub(1)));
    }

    /// Moves the focus; false at an edge. Up and down keep the column; down
    /// from a column with no game in the last row goes to the last game.
    pub(super) fn move_focus(&mut self, direction: Direction) -> bool {
        let Some(last) = self.games.len().checked_sub(1) else {
            return false;
        };
        let columns = self.columns.max(1);
        let column = self.focus % columns;
        let next = match direction {
            Direction::Left if column > 0 => self.focus - 1,
            Direction::Right if column + 1 < columns && self.focus < last => self.focus + 1,
            Direction::Up if self.focus >= columns => self.focus - columns,
            Direction::Down if self.focus / columns < last / columns => {
                (self.focus + columns).min(last)
            }
            _ => return false,
        };
        self.focus = next;
        true
    }

    /// Jumps up or down, by letter in title order and by page in another;
    /// false at an end.
    pub(super) fn jump(&mut self, direction: Direction, library: &Library) -> bool {
        let next = match self.sort {
            Sort::Name => self.next_letter(direction, library),
            Sort::LastPlayed | Sort::PlayTime => self.next_page(direction),
        };
        next.filter(|&next| next != self.focus)
            .inspect(|&next| self.focus = next)
            .is_some()
    }

    /// The first game of the next letter, or of the one before. Past the
    /// first or the last letter, the first or the last game.
    fn next_letter(&self, direction: Direction, library: &Library) -> Option<usize> {
        let last = self.games.len().checked_sub(1)?;
        let letter = |position: usize| library.letter(self.games[position]);
        let start = |position: usize| {
            (0..position)
                .rev()
                .find(|&before| letter(before) != letter(position))
                .map_or(0, |before| before + 1)
        };
        Some(if direction == Direction::Up {
            start(start(self.focus).saturating_sub(1))
        } else {
            (self.focus..=last)
                .find(|&after| letter(after) != letter(self.focus))
                .unwrap_or(last)
        })
    }

    /// The game of the same column, as many rows away as show at once, or in
    /// the first or the last row.
    fn next_page(&self, direction: Direction) -> Option<usize> {
        let last = self.games.len().checked_sub(1)?;
        let columns = self.columns.max(1);
        let page = self.rows.max(1);
        let row = self.focus / columns;
        let row = if direction == Direction::Up {
            row.saturating_sub(page)
        } else if row == last / columns {
            return None;
        } else {
            (row + page).min(last / columns)
        };
        Some((row * columns + self.focus % columns).min(last))
    }

    /// The letter of the focused game, after a jump by letter.
    pub(super) fn letter(&self, library: &Library) -> Option<char> {
        let focused = self.focused().filter(|_| self.sort == Sort::Name)?;
        Some(library.letter(focused))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hearth_games::InvalidGameId;
    use hearth_library::Game;

    use super::*;
    use crate::library::tests::{game, library, played};

    const COLUMNS: usize = 6;

    fn grid(library: &Library, sort: Sort) -> Grid {
        let mut grid = Grid::new(library, sort);
        grid.lay_out(COLUMNS, 2);
        grid
    }

    fn of(index: usize, system: SystemId) -> Result<Game, InvalidGameId> {
        Ok(Game {
            system,
            ..game(index)?
        })
    }

    /// One game for each title, in title order.
    fn titled(titles: &[&str]) -> Result<Library, InvalidGameId> {
        let games = titles.iter().enumerate().map(|(index, &title)| {
            Ok(Game {
                title: title.into(),
                ..game(index)?
            })
        });
        Ok(Library::new(games.collect::<Result<_, _>>()?))
    }

    #[test]
    fn every_system_has_its_place_in_the_panel() {
        for system in SystemId::ALL {
            assert!(SYSTEMS.contains(&system), "{system}");
        }
    }

    #[test]
    fn each_sort_has_its_order() -> Result<(), InvalidGameId> {
        let long = Game {
            play_time: Duration::from_secs(60),
            ..played(1, 10)?
        };
        let library = Library::new(vec![game(0)?, long, played(2, 20)?]);
        assert_eq!(grid(&library, Sort::LastPlayed).games(), [2, 1, 0]);
        assert_eq!(grid(&library, Sort::Name).games(), [0, 1, 2]);
        assert_eq!(grid(&library, Sort::PlayTime).games(), [1, 0, 2]);
        Ok(())
    }

    #[test]
    fn the_focus_is_on_the_game_it_was_on_while_that_one_shows() -> Result<(), InvalidGameId> {
        let library = Library::new(vec![game(0)?, played(1, 10)?, played(2, 20)?, game(3)?]);
        let mut grid = grid(&library, Sort::Name);
        assert!(grid.choose(SortRow::Sort(Sort::LastPlayed), Some(1), &library));
        assert_eq!((grid.games(), grid.focus()), (&[2, 1, 0, 3][..], 1));
        assert!(!grid.choose(SortRow::NeverPlayed, Some(1), &library));
        assert_eq!((grid.games(), grid.focus()), (&[0, 3][..], 0));
        grid.choose(SortRow::NeverPlayed, Some(1), &library);
        assert_eq!(grid.focused(), Some(1), "again, once it shows again");
        Ok(())
    }

    #[test]
    fn the_filters_add_up_to_an_empty_grid() -> Result<(), InvalidGameId> {
        let played = Game {
            system: SystemId::Nes,
            ..played(1, 10)?
        };
        let library = Library::new(vec![game(0)?, played]);
        let mut grid = grid(&library, Sort::LastPlayed);
        grid.choose(SortRow::System(Some(SystemId::Nes)), None, &library);
        assert_eq!(grid.games(), [1]);
        grid.choose(SortRow::NeverPlayed, None, &library);
        assert_eq!((grid.games(), grid.focused()), (&[][..], None));
        for direction in [
            Direction::Up,
            Direction::Down,
            Direction::Left,
            Direction::Right,
        ] {
            assert!(!grid.move_focus(direction));
        }
        for direction in [Direction::Up, Direction::Down] {
            assert!(!grid.jump(direction, &library));
        }
        grid.open(&library);
        assert_eq!(grid.filter(), Filter::default());
        assert_eq!(grid.games(), [1, 0]);
        Ok(())
    }

    #[test]
    fn the_panel_offers_the_systems_from_two_on_and_reset_after_a_change()
    -> Result<(), InvalidGameId> {
        let mut library = library(2)?;
        let mut grid = grid(&library, Sort::LastPlayed);
        let always = [
            SortRow::Sort(Sort::LastPlayed),
            SortRow::Sort(Sort::Name),
            SortRow::Sort(Sort::PlayTime),
            SortRow::NeverPlayed,
        ];
        assert_eq!(grid.panel_rows(&library), always);

        library.add(of(2, SystemId::Nds)?);
        library.add(of(3, SystemId::N3ds)?);
        let systems = [
            SortRow::System(None),
            SortRow::System(Some(SystemId::Gba)),
            SortRow::System(Some(SystemId::N3ds)),
            SortRow::System(Some(SystemId::Nds)),
        ];
        let rows = [&always[..], &systems].concat();
        assert_eq!(grid.panel_rows(&library), rows);

        grid.choose(SortRow::Sort(Sort::Name), None, &library);
        grid.choose(SortRow::System(Some(SystemId::Nds)), None, &library);
        assert_eq!(grid.panel_rows(&library).last(), Some(&SortRow::Reset));
        assert!(grid.is_chosen(SortRow::System(Some(SystemId::Nds))));
        assert!(grid.choose(SortRow::Reset, None, &library), "the sort too");
        assert_eq!(grid.panel_rows(&library), rows);
        assert!(grid.is_chosen(SortRow::FIRST));
        Ok(())
    }

    #[test]
    fn a_system_without_a_game_left_is_no_filter() -> Result<(), InvalidGameId> {
        let mut library = Library::new(vec![game(0)?, of(1, SystemId::Nes)?]);
        let mut grid = grid(&library, Sort::Name);
        grid.choose(SortRow::System(Some(SystemId::Nes)), None, &library);
        assert_eq!(grid.games(), [1]);
        library.remove(1);
        grid.refresh(&library);
        assert_eq!((grid.games(), grid.filter()), (&[0][..], Filter::default()));
        Ok(())
    }

    #[test]
    fn a_game_that_comes_or_goes_leaves_the_focus_on_its_game() -> Result<(), InvalidGameId> {
        let mut library = library(4)?;
        let mut grid = grid(&library, Sort::Name);
        grid.focus = 2;
        library.remove(0);
        grid.refresh(&library);
        assert_eq!((grid.focus(), grid.focused()), (1, Some(2)));
        library.add(game(0)?);
        grid.refresh(&library);
        assert_eq!((grid.focus(), grid.focused()), (2, Some(2)));
        library.remove(2);
        grid.refresh(&library);
        assert_eq!(grid.focused(), Some(3), "the one that takes its place");
        library.remove(3);
        grid.refresh(&library);
        assert_eq!(grid.focused(), Some(1), "or the last one");
        Ok(())
    }

    #[test]
    fn the_grid_keeps_the_column_and_never_wraps() -> Result<(), InvalidGameId> {
        let mut grid = grid(&library(14)?, Sort::Name);
        assert!(!grid.move_focus(Direction::Left));
        assert!(!grid.move_focus(Direction::Up));
        for _ in 0..5 {
            assert!(grid.move_focus(Direction::Right));
        }
        assert!(!grid.move_focus(Direction::Right), "no wrap to row 2");
        assert_eq!(grid.focus(), 5);
        assert!(grid.move_focus(Direction::Down));
        assert_eq!(grid.focus(), 11);
        assert!(grid.move_focus(Direction::Down));
        assert_eq!(
            grid.focus(),
            13,
            "down onto a partial last row lands on its last game"
        );
        assert!(!grid.move_focus(Direction::Down));
        assert!(grid.move_focus(Direction::Up));
        assert_eq!(grid.focus(), 7);
        Ok(())
    }

    #[test]
    fn a_jump_goes_by_letter_in_title_order() -> Result<(), InvalidGameId> {
        let library = titled(&["1942", "Alba", "Axel", "Éclair", "Echo", "Zelda", "Zuma"])?;
        let mut grid = grid(&library, Sort::Name);
        let mut jumps = |direction| {
            let mut stops = Vec::new();
            while grid.jump(direction, &library) {
                stops.push((grid.focus(), grid.letter(&library)));
            }
            stops
        };
        assert_eq!(
            jumps(Direction::Down),
            [
                (1, Some('A')),
                (3, Some('E')),
                (5, Some('Z')),
                (6, Some('Z'))
            ],
            "the last game after the last letter"
        );
        assert_eq!(
            jumps(Direction::Up),
            [(3, Some('E')), (1, Some('A')), (0, Some('#'))]
        );
        Ok(())
    }

    #[test]
    fn a_jump_goes_by_page_in_another_order() -> Result<(), InvalidGameId> {
        let library = library(32)?;
        let mut grid = grid(&library, Sort::LastPlayed);
        grid.focus = 3;
        let mut jumps = |direction| {
            let mut stops = Vec::new();
            while grid.jump(direction, &library) {
                assert_eq!(grid.letter(&library), None);
                stops.push(grid.focus());
            }
            stops
        };
        assert_eq!(
            jumps(Direction::Down),
            [15, 27, 31],
            "the last row is short"
        );
        assert_eq!(jumps(Direction::Up), [19, 7, 1]);
        Ok(())
    }
}
