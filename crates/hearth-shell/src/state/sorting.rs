//! The order and the filters of the library, and the panel that sets them
//! (`docs/design/content.md`, "Sort and filter").

use hearth_games::SystemId;

use super::{Act, Direction, Effect, HomeView, Shell, step_in};
use crate::library::{Library, initial};
use crate::settings::LibrarySort;

/// Which games the library shows. It shows them all again once the player
/// leaves it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Filter {
    /// Only those that the current profile never played.
    pub never_played: bool,
    /// Only those of this system.
    pub platform: Option<SystemId>,
}

impl Filter {
    fn shows(self, library: &Library, game: usize) -> bool {
        let on_platform = |platform| {
            library
                .get(game)
                .is_some_and(|title| title.system == platform)
        };
        (!self.never_played || library.play(game).last_played.is_none())
            && self.platform.is_none_or(on_platform)
    }
}

/// A row of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortingRow {
    Sort(LibrarySort),
    NeverPlayed,
    /// None for every platform. They show with games of two of them.
    Platform(Option<SystemId>),
    /// Shows while a value is not its default.
    Reset,
}

impl SortingRow {
    /// The panel opens on its first row.
    pub(super) const FIRST: Self = Self::Sort(LibrarySort::ALL[0]);
}

impl Shell {
    /// The focused row of the panel; none while it is closed.
    pub fn sorting(&self) -> Option<SortingRow> {
        self.home.sorting
    }

    pub fn sorting_rows(&self) -> Vec<SortingRow> {
        let platforms = self.platforms();
        let every = (!platforms.is_empty()).then_some(None);
        let changed = self.preferences.library_sort != LibrarySort::default() || self.is_filtered();
        LibrarySort::ALL
            .into_iter()
            .map(SortingRow::Sort)
            .chain([SortingRow::NeverPlayed])
            .chain(
                every
                    .into_iter()
                    .chain(platforms.into_iter().map(Some))
                    .map(SortingRow::Platform),
            )
            .chain(changed.then_some(SortingRow::Reset))
            .collect()
    }

    /// The platforms to choose from, in the order of their names: those of the
    /// games of the console, when there are two or more.
    fn platforms(&self) -> Vec<SystemId> {
        let held = |system: &SystemId| {
            self.library.rows().iter().any(|&game| {
                self.library
                    .get(game)
                    .is_some_and(|title| title.system == *system)
            })
        };
        let platforms: Vec<_> = self.platform_order.iter().copied().filter(held).collect();
        if platforms.len() < 2 {
            Vec::new()
        } else {
            platforms
        }
    }

    /// Whether the tab of the library can be sorted and filtered.
    pub fn sorting_offered(&self) -> bool {
        self.home.library_tab.is_sorted()
    }

    pub fn is_filtered(&self) -> bool {
        self.home.filter != Filter::default()
    }

    /// Those of `games` that the filters show.
    pub(super) fn filtered(&self, mut games: Vec<usize>) -> Vec<usize> {
        games.retain(|&game| self.home.filter.shows(&self.library, game));
        games
    }

    /// A game removed may leave no platform to choose from.
    pub(super) fn forget_gone_platform(&mut self) {
        let platforms = self.platforms();
        self.home
            .filter
            .platform
            .take_if(|platform| !platforms.contains(platform));
    }

    /// Whether the library has the input, with no layer over it.
    pub(super) fn library_in_front(&self) -> bool {
        self.screen == super::Screen::HOME
            && self.home.view == HomeView::Library
            && self.home.sorting.is_none()
            && self.who_plays.is_none()
            && !self.system_layer_open()
    }

    /// Y opens the panel over a tab that it sorts, and closes it.
    pub(super) fn toggle_sorting(&mut self) {
        if self.library_in_front() && self.home.library_tab.is_sorted() {
            self.home.sorting = Some(SortingRow::FIRST);
        } else if !self.system_layer_open() && self.screen == super::Screen::HOME {
            self.home.sorting = None;
        }
    }

    pub(super) fn act_sorting(
        &mut self,
        row: SortingRow,
        action: Act,
        repeat: bool,
    ) -> Vec<Effect> {
        match action {
            Act::Back => {
                self.home.sorting = None;
                Vec::new()
            }
            Act::Move(direction @ (Direction::Up | Direction::Down)) => {
                match step_in(&self.sorting_rows(), Some(row), direction) {
                    Some(next) => {
                        self.home.sorting = Some(next);
                        Vec::new()
                    }
                    None => self.boundary(Some(direction), repeat),
                }
            }
            Act::Move(direction) => self.boundary(Some(direction), repeat),
            Act::Accept => self.choose_sorting(row),
        }
    }

    /// Applies at once. The focus of the library stays on its game, or goes to
    /// the first one when that game does not show any more.
    fn choose_sorting(&mut self, row: SortingRow) -> Vec<Effect> {
        let focused = self.focused_in_library();
        let sort = self.preferences.library_sort;
        match row {
            SortingRow::Sort(sort) => self.preferences.library_sort = sort,
            SortingRow::NeverPlayed => {
                self.home.filter.never_played = !self.home.filter.never_played;
            }
            SortingRow::Platform(platform) => self.home.filter.platform = platform,
            SortingRow::Reset => {
                self.preferences.library_sort = LibrarySort::default();
                self.home.filter = Filter::default();
                self.home.sorting = self.sorting_rows().last().copied();
            }
        }
        self.home.library_focus = 0;
        self.follow_in_tab(focused);
        if self.preferences.library_sort == sort {
            Vec::new()
        } else {
            vec![Effect::StoreSettings]
        }
    }

    /// L2 and R2: the first game of the letter before or after, by name, and
    /// otherwise a page of the grid.
    pub(super) fn jump(&mut self, forward: bool, repeat: bool) -> Vec<Effect> {
        if !self.library_in_front() {
            return Vec::new();
        }
        let titles = self.in_tab();
        let by_letter =
            self.home.library_tab.is_sorted() && self.preferences.library_sort == LibrarySort::Name;
        let (moved, letter) = if by_letter {
            let letters: Vec<_> = titles
                .iter()
                .map(|&game| {
                    self.library
                        .get(game)
                        .and_then(|title| initial(&title.title))
                })
                .collect();
            let place = first_of_next(&letters, self.home.library_focus, forward);
            if let Some(place) = place {
                self.home.library_focus = place;
            }
            let letter = place.map(|place| match letters.into_iter().nth(place).flatten() {
                Some(letter) => letter,
                None => "#".to_owned(),
            });
            (place.is_some(), letter)
        } else {
            (self.home.turn_page(forward, titles.len()), None)
        };
        if moved {
            self.sound = self.move_sound(repeat);
            letter.map(Effect::ShowLetter).into_iter().collect()
        } else {
            self.sound = (!repeat).then_some(hearth_design::sounds::Sound::Boundary);
            let direction = if forward {
                Direction::Down
            } else {
                Direction::Up
            };
            self.boundary(Some(direction), repeat)
        }
    }
}

/// The first place of the run of equal elements after the one that holds
/// `from`, or before it; none past the last one.
fn first_of_next<T: PartialEq>(runs: &[T], from: usize, forward: bool) -> Option<usize> {
    let current = runs.get(from)?;
    if forward {
        (from..runs.len()).find(|&place| runs[place] != *current)
    } else {
        let last = (0..from).rev().find(|&place| runs[place] != *current)?;
        let before = (0..last).rev().find(|&place| runs[place] != runs[last]);
        Some(before.map_or(0, |place| place + 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jump_lands_on_the_first_of_the_next_letter() {
        let letters = ["#", "A", "A", "A", "C", "C"];
        let jumps = [
            (0, true, Some(1)),
            (2, true, Some(4)),
            (4, true, None),
            (5, false, Some(1)),
            (3, false, Some(0)),
            (0, false, None),
        ];
        for (from, forward, to) in jumps {
            assert_eq!(first_of_next(&letters, from, forward), to);
        }
        assert_eq!(first_of_next::<u8>(&[], 0, true), None);
    }
}
