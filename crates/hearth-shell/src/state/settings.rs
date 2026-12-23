//! The Settings screen: its sections, their rows, the pages they open, and
//! the focus among them (`docs/design/content.md`, "Settings").

use std::collections::BTreeMap;

use hearth_games::{ButtonLayout, Picture, Surround};

use super::update::{UpdateButton, UpdateStep};
use super::{Direction, Edited, step_in};
use crate::language::Language;
use crate::settings::{Preferences, ScreenOff, SleepAfter, UiScale};

/// The rows of the page of the date and the time.
pub(super) const CLOCK_ROWS: [Edited; 2] = [Edited::Date, Edited::Time];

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
    Sound,
    Controllers,
    /// Language and region.
    Region,
    System,
}

impl Section {
    pub const ALL: [Self; 5] = [
        Self::Display,
        Self::Sound,
        Self::Controllers,
        Self::Region,
        Self::System,
    ];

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
    InterfaceSounds,
    ButtonsInGames,
    Vibration,
    Language,
    /// The arrangement of the letters of the on-screen keyboard.
    KeyboardLayout,
    TimeZone,
    DateAndTime,
    TimeFormat,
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
    /// A opens a page.
    Page(Page),
    /// A opens the lists of the time zones, once they are read.
    TimeZones,
}

/// A page opened from a row, in place of the content column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    /// The languages, one of which is chosen.
    Language,
    /// The date and the time, edited there.
    DateAndTime,
    SystemUpdate,
    About,
    /// The stage of the factory reset, on its safe choice.
    FactoryReset,
}

impl SettingsRow {
    const ALL: [Self; 19] = [
        Self::InterfaceSize,
        Self::ScreenOff,
        Self::SleepAfter,
        Self::Picture,
        Self::Surround,
        Self::FillScreen,
        Self::Screen,
        Self::InterfaceSounds,
        Self::ButtonsInGames,
        Self::Vibration,
        Self::Language,
        Self::KeyboardLayout,
        Self::TimeZone,
        Self::DateAndTime,
        Self::TimeFormat,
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
            Self::InterfaceSounds => Section::Sound,
            Self::ButtonsInGames | Self::Vibration => Section::Controllers,
            Self::Language
            | Self::KeyboardLayout
            | Self::TimeZone
            | Self::DateAndTime
            | Self::TimeFormat => Section::Region,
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
            | Self::ButtonsInGames
            | Self::KeyboardLayout
            | Self::TimeFormat => RowKind::Value,
            Self::FillScreen | Self::InterfaceSounds | Self::Vibration | Self::ReducedMotion => {
                RowKind::Toggle
            }
            Self::Language => RowKind::Page(Page::Language),
            Self::TimeZone => RowKind::TimeZones,
            Self::DateAndTime => RowKind::Page(Page::DateAndTime),
            Self::SystemUpdate => RowKind::Page(Page::SystemUpdate),
            Self::About => RowKind::Page(Page::About),
            Self::FactoryReset => RowKind::Page(Page::FactoryReset),
        }
    }
}

impl Preferences {
    /// Moves the value of `row` one on or one back, past its last value to
    /// the first, and switches a toggle. The displays keep the Screen row's,
    /// and those of the keyboard layout and of the time format are at first
    /// the language's.
    pub(super) fn change(&mut self, row: SettingsRow, forward: bool) {
        match row {
            SettingsRow::InterfaceSize => cycle(&mut self.ui_scale, &UiScale::ALL, forward),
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
            SettingsRow::InterfaceSounds => self.interface_sounds = !self.interface_sounds,
            SettingsRow::Vibration => self.vibration = !self.vibration,
            SettingsRow::ReducedMotion => self.reduced_motion = !self.reduced_motion,
            SettingsRow::Screen
            | SettingsRow::Language
            | SettingsRow::KeyboardLayout
            | SettingsRow::TimeZone
            | SettingsRow::DateAndTime
            | SettingsRow::TimeFormat
            | SettingsRow::SystemUpdate
            | SettingsRow::About
            | SettingsRow::FactoryReset => {}
        }
    }
}

pub(super) fn cycle<T: Copy + PartialEq>(value: &mut T, values: &[T], forward: bool) {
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
    /// On the page of the languages, on one of them.
    Language(Language),
    /// On the page of the date and the time, on one of them.
    DateAndTime(Edited),
    /// On the System update page, in place of the content column: on its row
    /// while it has one.
    Update,
    /// On the stage of the update, in place of the whole screen.
    UpdateStage {
        step: UpdateStep,
        focus: UpdateButton,
    },
    /// On the page, which takes no focus.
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

    /// Opens a page, on the `language` in use or its first row.
    pub(super) fn open(&mut self, page: Page, language: Language) {
        self.place = match page {
            Page::Language => Place::Language(language),
            Page::DateAndTime => Place::DateAndTime(CLOCK_ROWS[0]),
            Page::SystemUpdate => Place::Update,
            Page::About => Place::About,
            Page::FactoryReset => Place::FactoryReset(ResetButton::Back),
        };
    }

    /// Moves in a page; false at an end.
    pub(super) fn move_on_page(&mut self, direction: Direction) -> bool {
        if matches!(direction, Direction::Left | Direction::Right) {
            return false;
        }
        let moved = match self.place {
            Place::Language(language) => {
                let languages: Vec<_> = Language::all().collect();
                step_in(&languages, Some(language), direction).map(Place::Language)
            }
            Place::DateAndTime(row) => {
                step_in(&CLOCK_ROWS, Some(row), direction).map(Place::DateAndTime)
            }
            Place::FactoryReset(button) => {
                step_in(&ResetButton::ALL, Some(button), direction).map(Place::FactoryReset)
            }
            Place::Sections
            | Place::Rows
            | Place::Update
            | Place::UpdateStage { .. }
            | Place::About => None,
        };
        moved.inspect(|&place| self.place = place).is_some()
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
        assert_eq!(screen.row(FEW), Some(SettingsRow::InterfaceSounds));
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
