//! The Settings screen: its sections, their rows, the pages they open, and
//! the focus among them (`docs/design/content.md`, "Settings").

use std::collections::BTreeMap;

use hearth_games::{ButtonLayout, Picture, Surround};

use super::update::{UpdateButton, UpdateStep};
use super::{Direction, step_in};
use crate::settings::{Preferences, ScreenOff, SleepAfter, UiScale};

/// What the rows that do not always show depend on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Conditions {
    /// Whether there is a choice of screens.
    pub(super) screen_choice: bool,
    pub(super) can_sleep: bool,
}

/// A section of the navigation column, in its order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    #[default]
    Display,
    Controllers,
    System,
}

impl Section {
    pub const ALL: [Self; 3] = [Self::Display, Self::Controllers, Self::System];

    /// Its rows that show under the `conditions`.
    pub(super) fn rows(self, conditions: Conditions) -> Vec<SettingsRow> {
        SettingsRow::ALL
            .into_iter()
            .filter(|row| row.section() == self)
            .filter(|row| match row {
                SettingsRow::Screen => conditions.screen_choice,
                SettingsRow::SleepAfter => conditions.can_sleep,
                _ => true,
            })
            .collect()
    }
}

/// A row of the content column, in the order of its section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SettingsRow {
    InterfaceSize,
    ScreenOff,
    /// Shows where the console can sleep.
    SleepAfter,
    Picture,
    Surround,
    FillScreen,
    /// Which screens are on; shows while there is a choice.
    Screen,
    ButtonsInGames,
    Vibration,
    ReducedMotion,
    SystemUpdate,
    About,
    FactoryReset,
}

/// What the buttons do on a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    /// Left and right cycle its values.
    Value,
    /// A switches it.
    Toggle,
    /// A opens a page: the place it leads to.
    Page(Place),
}

impl SettingsRow {
    const ALL: [Self; 13] = [
        Self::InterfaceSize,
        Self::ScreenOff,
        Self::SleepAfter,
        Self::Picture,
        Self::Surround,
        Self::FillScreen,
        Self::Screen,
        Self::ButtonsInGames,
        Self::Vibration,
        Self::ReducedMotion,
        Self::SystemUpdate,
        Self::About,
        Self::FactoryReset,
    ];

    fn section(self) -> Section {
        match self {
            Self::InterfaceSize
            | Self::ScreenOff
            | Self::SleepAfter
            | Self::Picture
            | Self::Surround
            | Self::FillScreen
            | Self::Screen => Section::Display,
            Self::ButtonsInGames | Self::Vibration => Section::Controllers,
            Self::ReducedMotion | Self::SystemUpdate | Self::About | Self::FactoryReset => {
                Section::System
            }
        }
    }

    pub fn kind(self) -> RowKind {
        match self {
            Self::InterfaceSize
            | Self::ScreenOff
            | Self::SleepAfter
            | Self::Picture
            | Self::Surround
            | Self::Screen
            | Self::ButtonsInGames => RowKind::Value,
            Self::FillScreen | Self::Vibration | Self::ReducedMotion => RowKind::Toggle,
            Self::SystemUpdate => RowKind::Page(Place::Update),
            Self::About => RowKind::Page(Place::About),
            Self::FactoryReset => RowKind::Page(Place::FactoryReset(ResetButton::Back)),
        }
    }
}

impl Preferences {
    /// Moves the value of `row` one on or one back, past its last value to
    /// the first, and switches a toggle. The displays keep the Screen row's.
    pub(super) fn change(&mut self, row: SettingsRow, forward: bool) {
        match row {
            SettingsRow::InterfaceSize => cycle(
                &mut self.ui_scale,
                &[UiScale::Standard, UiScale::Large, UiScale::Larger],
                forward,
            ),
            SettingsRow::ScreenOff => cycle(&mut self.screen_off, &ScreenOff::ALL, forward),
            SettingsRow::SleepAfter => cycle(&mut self.sleep_after, &SleepAfter::ALL, forward),
            SettingsRow::Picture => cycle(
                &mut self.picture.picture,
                &[Picture::Sharp, Picture::Soft, Picture::Original],
                forward,
            ),
            SettingsRow::Surround => cycle(
                &mut self.picture.surround,
                &[Surround::Black, Surround::Blurred],
                forward,
            ),
            SettingsRow::FillScreen => self.picture.fill_screen = !self.picture.fill_screen,
            SettingsRow::ButtonsInGames => cycle(
                &mut self.buttons_in_games,
                &[ButtonLayout::Original, ButtonLayout::Matching],
                forward,
            ),
            SettingsRow::Vibration => self.vibration = !self.vibration,
            SettingsRow::ReducedMotion => self.reduced_motion = !self.reduced_motion,
            SettingsRow::Screen
            | SettingsRow::SystemUpdate
            | SettingsRow::About
            | SettingsRow::FactoryReset => {}
        }
    }
}

fn cycle<T: Copy + PartialEq>(value: &mut T, values: &[T], forward: bool) {
    if let Some(index) = values.iter().position(|other| other == value) {
        let step = if forward { 1 } else { values.len() - 1 };
        *value = values[(index + step) % values.len()];
    }
}

/// Where the focus is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Place {
    #[default]
    Sections,
    Rows,
    /// On the System update page, in place of the content column: on its row
    /// while it has one.
    Update,
    /// On the stage of the update, in place of the whole screen.
    UpdateStage {
        step: UpdateStep,
        focus: UpdateButton,
    },
    /// On the page, in place of the content column, which takes no focus.
    About,
    /// On the stage, in place of the whole screen, which explains the reset.
    FactoryReset(ResetButton),
}

/// The buttons of the factory reset's stage, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResetButton {
    /// The safe choice, focused when the stage opens.
    Back,
    /// Asks to confirm.
    Erase,
}

impl ResetButton {
    pub(super) const ALL: [Self; 2] = [Self::Back, Self::Erase];
}

/// The Settings screen, from its opening until it is left.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct SettingsScreen {
    section: Section,
    pub(super) place: Place,
    /// The row focused last in each section visited.
    focused: BTreeMap<Section, SettingsRow>,
}

impl SettingsScreen {
    pub fn section(&self) -> Section {
        self.section
    }

    pub fn place(&self) -> Place {
        self.place
    }

    /// The rows of the section shown.
    pub(super) fn rows(&self, conditions: Conditions) -> Vec<SettingsRow> {
        self.section.rows(conditions)
    }

    /// The row focused last in the section shown, at first its first one.
    /// When that row does not show any more, the next one, or else the one
    /// before it.
    pub(super) fn row(&self, conditions: Conditions) -> Option<SettingsRow> {
        let rows = self.rows(conditions);
        let focused = self.focused.get(&self.section);
        rows.iter()
            .find(|&row| Some(row) >= focused)
            .or(rows.last())
            .copied()
    }

    /// Forgets a focused row that does not show any more, so that it does not
    /// take the focus back when it does again.
    pub(super) fn settle_row(&mut self, conditions: Conditions) {
        if let Some(row) = self.row(conditions)
            && let Some(focused) = self.focused.get_mut(&self.section)
        {
            *focused = row;
        }
    }

    /// Moves up or down the navigation column; false at an end.
    pub(super) fn move_section(&mut self, direction: Direction) -> bool {
        step_in(&Section::ALL, Some(self.section), direction)
            .inspect(|&section| self.section = section)
            .is_some()
    }

    /// Moves up or down the section's rows; false at an end.
    pub(super) fn move_row(&mut self, direction: Direction, conditions: Conditions) -> bool {
        step_in(&self.rows(conditions), self.row(conditions), direction)
            .inspect(|&row| {
                self.focused.insert(self.section, row);
            })
            .is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Conditions = Conditions {
        screen_choice: true,
        can_sleep: true,
    };
    const FEW: Conditions = Conditions {
        screen_choice: false,
        can_sleep: false,
    };

    #[test]
    fn rows_are_listed_by_section_in_their_order() {
        let mut screen = SettingsScreen::default();
        let mut listed = Vec::new();
        loop {
            let rows = screen.rows(ALL);
            assert!(!rows.is_empty(), "{:?} has a row", screen.section);
            listed.extend(rows);
            if !screen.move_section(Direction::Down) {
                break;
            }
        }
        assert_eq!(listed, SettingsRow::ALL);
        assert!(listed.is_sorted());
    }

    #[test]
    fn each_section_keeps_its_row() {
        let mut screen = SettingsScreen::default();
        assert_eq!(screen.row(FEW), Some(SettingsRow::InterfaceSize));
        assert!(!screen.move_row(Direction::Up, FEW));
        assert!(screen.move_row(Direction::Down, FEW));
        assert!(screen.move_section(Direction::Down));
        assert_eq!(screen.row(FEW), Some(SettingsRow::ButtonsInGames));
        assert!(screen.move_section(Direction::Up));
        assert_eq!(screen.row(FEW), Some(SettingsRow::ScreenOff));
        assert!(!screen.move_section(Direction::Up));
    }

    #[test]
    fn values_cycle_both_ways_and_toggles_switch() {
        let mut preferences = Preferences::default();
        for size in [UiScale::Larger, UiScale::Large, UiScale::Standard] {
            preferences.change(SettingsRow::InterfaceSize, false);
            assert_eq!(preferences.ui_scale, size);
        }
        for picture in [Picture::Soft, Picture::Original, Picture::Sharp] {
            preferences.change(SettingsRow::Picture, true);
            assert_eq!(preferences.picture.picture, picture);
        }
        preferences.change(SettingsRow::Vibration, true);
        assert!(!preferences.vibration);
        preferences.change(SettingsRow::Vibration, true);
        assert_eq!(preferences, Preferences::default());
    }

    #[test]
    fn focus_leaves_the_screen_row_with_it() {
        let mut screen = SettingsScreen::default();
        while screen.move_row(Direction::Down, ALL) {}
        assert_eq!(screen.row(ALL), Some(SettingsRow::Screen));
        screen.settle_row(FEW);
        assert_eq!(screen.row(FEW), Some(SettingsRow::FillScreen));
        screen.settle_row(ALL);
        assert_eq!(screen.row(ALL), Some(SettingsRow::FillScreen));
    }
}
