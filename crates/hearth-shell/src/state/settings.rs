//! The Settings screen: its sections, their rows, the pages they open, and
//! the focus among them (`docs/design/content.md`, "Settings").

use std::collections::BTreeMap;

use hearth_games::{ButtonLayout, Picture, Surround};
use hearth_library::GamesDriveId;

use super::games_drives::DriveFocus;
use super::update::{UpdateButton, UpdateStep};
use super::{Direction, Edited, step_in};
use crate::language::Language;
use crate::settings::{ConfirmButton, Preferences, ScreenOff, SleepAfter, SleepAfterOnTv, UiScale};

/// The rows of the page of the date and the time.
pub(super) const CLOCK_ROWS: [Edited; 2] = [Edited::Date, Edited::Time];

/// What the rows that do not always show depend on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Conditions {
    /// Whether there is a choice of screens.
    pub(super) screen_choice: bool,
    pub(super) can_sleep: bool,
    /// Whether there is a sound output.
    pub(super) volume: bool,
    /// Whether the console has a screen of its own.
    pub(super) panel: bool,
    /// Whether the picture of games fills the screen.
    pub(super) screen_filled: bool,
    /// Whether there is a port for a network cable.
    pub(super) wired: bool,
    /// Whether there is a Wi-Fi adapter.
    pub(super) wifi: bool,
    /// How many networks are listed; none while Wi-Fi is off.
    pub(super) networks: Option<usize>,
    /// Whether there is a radio that airplane mode turns off.
    pub(super) radio: bool,
    /// Whether there is a Bluetooth adapter.
    pub(super) bluetooth: bool,
    pub(super) airplane_mode: bool,
    /// How many controllers are connected otherwise than as a paired device.
    pub(super) controllers: usize,
    /// Whether the machine has a built-in keyboard and tells when it is
    /// folded back.
    pub(super) foldable_keyboard: bool,
    /// Whether there are players to put in order.
    pub(super) players: bool,
    /// How many controllers and keyboards are listed as paired.
    pub(super) devices: usize,
    /// How many headphones are listed as paired.
    pub(super) headphones: usize,
    /// Whether there are games on the console.
    pub(super) games: bool,
    /// Whether there are saves of games that are not on the console.
    pub(super) kept_saves: bool,
    /// Whether new games can go elsewhere than on the console.
    pub(super) places: bool,
    /// How many drives keep games.
    pub(super) drives: usize,
    /// How many disks can be prepared for games.
    pub(super) disks: usize,
    /// Whether the charge of the battery can be limited.
    pub(super) charge_limit: bool,
}

/// A section of the navigation column, in its order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    #[default]
    Display,
    Sound,
    Controllers,
    /// Shows with the hardware for a network.
    Network,
    Storage,
    /// Language and region.
    Region,
    System,
}

impl Section {
    const ALL: [Self; 7] = [
        Self::Display,
        Self::Sound,
        Self::Controllers,
        Self::Network,
        Self::Storage,
        Self::Region,
        Self::System,
    ];

    /// Those that show under the `conditions`.
    pub(super) fn shown(conditions: Conditions) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|&section| section != Self::Network || conditions.wired || conditions.radio)
            .collect()
    }

    /// Its rows that show under the `conditions`.
    pub(super) fn rows(self, conditions: Conditions) -> Vec<SettingsRow> {
        let networks = (0..conditions.networks.unwrap_or_default()).map(SettingsRow::Network);
        let controllers = (0..conditions.controllers).map(SettingsRow::Controller);
        let devices = (0..conditions.devices).map(SettingsRow::Device);
        let headphones = (0..conditions.headphones).map(SettingsRow::Headphones);
        let drives = (0..conditions.drives).map(SettingsRow::GamesDrive);
        let disks = (0..conditions.disks).map(SettingsRow::Disk);
        let mut rows: Vec<_> = SettingsRow::ALL
            .into_iter()
            .chain(networks)
            .chain(controllers)
            .chain(devices)
            .chain(headphones)
            .chain(drives)
            .chain(disks)
            .filter(|row| row.section() == self)
            .filter(|row| match row {
                SettingsRow::Screen => conditions.screen_choice,
                SettingsRow::Volume => conditions.volume,
                SettingsRow::SleepAfter => conditions.can_sleep && conditions.panel,
                SettingsRow::SleepAfterOnTv => conditions.can_sleep,
                SettingsRow::Surround => !conditions.screen_filled,
                SettingsRow::FoldedKeyboard => conditions.foldable_keyboard,
                SettingsRow::PlayerOrder => conditions.players,
                SettingsRow::PairHeadphones | SettingsRow::PairController => conditions.bluetooth,
                SettingsRow::AirplaneMode => conditions.radio,
                SettingsRow::Bluetooth => conditions.bluetooth && conditions.airplane_mode,
                SettingsRow::WiredConnection => conditions.wired,
                SettingsRow::Wifi => conditions.wifi,
                SettingsRow::OtherNetwork => conditions.networks.is_some(),
                SettingsRow::LookForUpdates => conditions.wired || conditions.wifi,
                SettingsRow::KeptSaves => conditions.kept_saves,
                SettingsRow::NewGamesPlace => conditions.places,
                SettingsRow::ChargeLimit => conditions.charge_limit,
                _ => true,
            })
            .collect();
        rows.sort_unstable();
        rows
    }

    /// Those that take the focus.
    pub(super) fn focusable_rows(self, conditions: Conditions) -> Vec<SettingsRow> {
        let mut rows = self.rows(conditions);
        rows.retain(|&row| match row {
            SettingsRow::GamesOnConsole => conditions.games,
            row => row.kind() != RowKind::ReadOnly,
        });
        rows
    }
}

/// A row of the content column, in the order of its section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SettingsRow {
    InterfaceSize,
    ReducedMotion,
    ScreenOff,
    /// Shows where the console can sleep and has a screen of its own.
    SleepAfter,
    /// Shows where the console can sleep.
    SleepAfterOnTv,
    /// Which screens are on; shows while there is a choice.
    Screen,
    Picture,
    FillScreen,
    /// Shows while the picture may leave a part of the screen empty.
    Surround,
    Volume,
    InterfaceSounds,
    /// Shows with a Bluetooth adapter.
    PairHeadphones,
    /// One of the headphones and speakers paired, by its place.
    Headphones(usize),
    /// One of the controllers connected otherwise than as a paired device, by
    /// its place.
    Controller(usize),
    ConfirmButton,
    ButtonsInGames,
    Vibration,
    /// Shows with a built-in keyboard that tells when it is folded back.
    FoldedKeyboard,
    /// Shows with two controllers.
    PlayerOrder,
    /// Shows with a Bluetooth adapter.
    PairController,
    /// One of the controllers and keyboards paired, by its place.
    Device(usize),
    /// Shows with a radio.
    AirplaneMode,
    /// Shows in airplane mode, with a Bluetooth adapter.
    Bluetooth,
    /// Shows with a port for a network cable.
    WiredConnection,
    /// Shows with a Wi-Fi adapter.
    Wifi,
    /// One of those listed, by its place.
    Network(usize),
    /// Joins a network that does not show its name.
    OtherNetwork,
    /// The room they take; opens their list, unless there is none.
    GamesOnConsole,
    /// The room they take.
    Saves,
    /// Those of the games that are not on the console; shows while there are any.
    KeptSaves,
    SystemData,
    FreeSpace,
    /// Shows while a drive for games is connected.
    NewGamesPlace,
    /// One of the drives that keep games, by its place.
    GamesDrive(usize),
    /// One of the disks that can be prepared for games, by its place.
    Disk(usize),
    Language,
    /// The arrangement of the letters of the on-screen keyboard.
    KeyboardLayout,
    TimeZone,
    DateAndTime,
    TimeFormat,
    /// Shows where the charge of the battery can be limited.
    ChargeLimit,
    SystemUpdate,
    /// Shows with the hardware for a network.
    LookForUpdates,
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
    /// A opens the stage of the update, on the step it is at.
    SystemUpdate,
    /// A opens the page of a network, or joins it.
    Network,
    /// A asks for a network's name.
    OtherNetwork,
    /// A opens the page of a controller or of a paired device.
    Device,
    /// A opens the stage that puts the players in order.
    PlayerOrder,
    /// A opens the page that pairs, unless Bluetooth is off.
    Pairing,
    /// A opens the list of the games.
    StorageGames,
    /// A opens the list of the saves without a game.
    KeptSaves,
    /// A opens the page of a drive for games.
    GamesDrive,
    /// A asks to erase the disk for games.
    Disk,
    /// It never takes the focus.
    ReadOnly,
}

/// A page opened from a row, in place of the content column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    /// The languages, one of which is chosen.
    Language,
    /// The date and the time, edited there.
    DateAndTime,
    About,
    /// The stage of the factory reset, on its safe choice.
    FactoryReset,
}

impl SettingsRow {
    /// But for the networks, the controllers, the devices, the headphones, the drives and the
    /// disks.
    const ALL: [Self; 39] = [
        Self::InterfaceSize,
        Self::ReducedMotion,
        Self::ScreenOff,
        Self::SleepAfter,
        Self::SleepAfterOnTv,
        Self::Screen,
        Self::Picture,
        Self::FillScreen,
        Self::Surround,
        Self::Volume,
        Self::InterfaceSounds,
        Self::PairHeadphones,
        Self::ConfirmButton,
        Self::ButtonsInGames,
        Self::Vibration,
        Self::FoldedKeyboard,
        Self::PlayerOrder,
        Self::PairController,
        Self::AirplaneMode,
        Self::Bluetooth,
        Self::WiredConnection,
        Self::Wifi,
        Self::OtherNetwork,
        Self::GamesOnConsole,
        Self::Saves,
        Self::KeptSaves,
        Self::SystemData,
        Self::FreeSpace,
        Self::NewGamesPlace,
        Self::Language,
        Self::KeyboardLayout,
        Self::TimeZone,
        Self::DateAndTime,
        Self::TimeFormat,
        Self::ChargeLimit,
        Self::SystemUpdate,
        Self::LookForUpdates,
        Self::About,
        Self::FactoryReset,
    ];

    fn section(self) -> Section {
        match self {
            Self::InterfaceSize
            | Self::ReducedMotion
            | Self::ScreenOff
            | Self::SleepAfter
            | Self::SleepAfterOnTv
            | Self::Picture
            | Self::FillScreen
            | Self::Surround
            | Self::Screen => Section::Display,
            Self::Volume | Self::InterfaceSounds | Self::PairHeadphones | Self::Headphones(_) => {
                Section::Sound
            }
            Self::Controller(_)
            | Self::ConfirmButton
            | Self::ButtonsInGames
            | Self::Vibration
            | Self::FoldedKeyboard
            | Self::PlayerOrder
            | Self::PairController
            | Self::Device(_) => Section::Controllers,
            Self::AirplaneMode
            | Self::Bluetooth
            | Self::WiredConnection
            | Self::Wifi
            | Self::Network(_)
            | Self::OtherNetwork => Section::Network,
            Self::GamesOnConsole
            | Self::Saves
            | Self::KeptSaves
            | Self::SystemData
            | Self::FreeSpace
            | Self::NewGamesPlace
            | Self::GamesDrive(_)
            | Self::Disk(_) => Section::Storage,
            Self::Language
            | Self::KeyboardLayout
            | Self::TimeZone
            | Self::DateAndTime
            | Self::TimeFormat => Section::Region,
            Self::ChargeLimit
            | Self::SystemUpdate
            | Self::LookForUpdates
            | Self::About
            | Self::FactoryReset => Section::System,
        }
    }

    pub fn kind(self) -> RowKind {
        match self {
            Self::InterfaceSize
            | Self::ScreenOff
            | Self::SleepAfter
            | Self::SleepAfterOnTv
            | Self::Picture
            | Self::Surround
            | Self::Screen
            | Self::Volume
            | Self::ConfirmButton
            | Self::ButtonsInGames
            | Self::KeyboardLayout
            | Self::NewGamesPlace
            | Self::TimeFormat => RowKind::Value,
            Self::FillScreen
            | Self::InterfaceSounds
            | Self::Vibration
            | Self::FoldedKeyboard
            | Self::AirplaneMode
            | Self::Bluetooth
            | Self::WiredConnection
            | Self::Wifi
            | Self::ChargeLimit
            | Self::ReducedMotion
            | Self::LookForUpdates => RowKind::Toggle,
            Self::Controller(_) | Self::Device(_) | Self::Headphones(_) => RowKind::Device,
            Self::PlayerOrder => RowKind::PlayerOrder,
            Self::PairHeadphones | Self::PairController => RowKind::Pairing,
            Self::Network(_) => RowKind::Network,
            Self::OtherNetwork => RowKind::OtherNetwork,
            Self::GamesOnConsole => RowKind::StorageGames,
            Self::KeptSaves => RowKind::KeptSaves,
            Self::GamesDrive(_) => RowKind::GamesDrive,
            Self::Disk(_) => RowKind::Disk,
            Self::Saves | Self::SystemData | Self::FreeSpace => RowKind::ReadOnly,
            Self::Language => RowKind::Page(Page::Language),
            Self::TimeZone => RowKind::TimeZones,
            Self::DateAndTime => RowKind::Page(Page::DateAndTime),
            Self::SystemUpdate => RowKind::SystemUpdate,
            Self::About => RowKind::Page(Page::About),
            Self::FactoryReset => RowKind::Page(Page::FactoryReset),
        }
    }
}

impl Preferences {
    /// Moves the value of `row` one on or one back, past its last value to
    /// the first, and switches a toggle. The displays keep the Screen row's,
    /// the sound server the volume, NetworkManager those of the network,
    /// airplane mode has parts of its own, those of the keyboard layout and of
    /// the time format are at first the language's, the drives give the places
    /// of new games, and UPower keeps the limit of the charge.
    pub(super) fn change(&mut self, row: SettingsRow, forward: bool) {
        match row {
            SettingsRow::InterfaceSize => cycle(&mut self.ui_scale, &UiScale::ALL, forward),
            SettingsRow::ScreenOff => cycle(&mut self.screen_off, &ScreenOff::ALL, forward),
            SettingsRow::SleepAfter => cycle(&mut self.sleep_after, &SleepAfter::ALL, forward),
            SettingsRow::SleepAfterOnTv => {
                cycle(&mut self.sleep_after_on_tv, &SleepAfterOnTv::ALL, forward);
            }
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
            SettingsRow::ConfirmButton => cycle(
                &mut self.confirm_button,
                &[ConfirmButton::Follow, ConfirmButton::Bottom],
                forward,
            ),
            SettingsRow::ButtonsInGames => cycle(
                &mut self.buttons_in_games,
                &[ButtonLayout::Original, ButtonLayout::Matching],
                forward,
            ),
            SettingsRow::InterfaceSounds => self.interface_sounds = !self.interface_sounds,
            SettingsRow::Vibration => self.vibration = !self.vibration,
            SettingsRow::FoldedKeyboard => {
                self.turn_off_folded_keyboard = !self.turn_off_folded_keyboard;
            }
            SettingsRow::ReducedMotion => self.reduced_motion = !self.reduced_motion,
            SettingsRow::LookForUpdates => self.look_for_updates = !self.look_for_updates,
            SettingsRow::Screen
            | SettingsRow::Volume
            | SettingsRow::PairHeadphones
            | SettingsRow::Headphones(_)
            | SettingsRow::Controller(_)
            | SettingsRow::PlayerOrder
            | SettingsRow::PairController
            | SettingsRow::Device(_)
            | SettingsRow::AirplaneMode
            | SettingsRow::Bluetooth
            | SettingsRow::WiredConnection
            | SettingsRow::Wifi
            | SettingsRow::Network(_)
            | SettingsRow::OtherNetwork
            | SettingsRow::GamesOnConsole
            | SettingsRow::Saves
            | SettingsRow::KeptSaves
            | SettingsRow::SystemData
            | SettingsRow::FreeSpace
            | SettingsRow::NewGamesPlace
            | SettingsRow::GamesDrive(_)
            | SettingsRow::Disk(_)
            | SettingsRow::Language
            | SettingsRow::KeyboardLayout
            | SettingsRow::TimeZone
            | SettingsRow::DateAndTime
            | SettingsRow::TimeFormat
            | SettingsRow::ChargeLimit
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
    /// On the page of the focused network, on one of its rows.
    Network(NetworkRow),
    /// On the page of the focused controller or paired device, on one of its
    /// rows.
    Controller(ControllerRow),
    /// On the page that tests the focused controller, which takes no focus.
    ControllerTest,
    /// On the stage that puts the players in order, in place of the whole
    /// screen.
    PlayerOrder,
    /// On the page that pairs, in place of the whole screen;
    /// [`super::Shell::focused_found`] tells where.
    Pairing,
    /// On the list of the games on the console, on one of them.
    StorageGames(usize),
    /// On the list of the saves without a game, on one of its rows.
    KeptSaves(usize),
    /// On the page of a drive for games.
    GamesDrive {
        id: GamesDriveId,
        focus: DriveFocus,
    },
    /// On the page of the languages, on one of them.
    Language(Language),
    /// On the page of the date and the time, on one of them.
    DateAndTime(Edited),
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

/// The rows of a network's page, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NetworkRow {
    /// Connects to the network, or leaves it.
    Connection,
    /// Asks to confirm.
    Forget,
}

impl NetworkRow {
    pub const ALL: [Self; 2] = [Self::Connection, Self::Forget];
}

/// The rows of the page of a controller or of a paired device, in their
/// order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControllerRow {
    /// Shows while it is a connected controller.
    Test,
    /// Asks to confirm; shows for a paired device.
    Forget,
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
    /// The screen on `page`, of the Storage section.
    pub(super) fn on_storage(page: Place) -> Self {
        Self {
            section: Section::Storage,
            place: page,
            focused: BTreeMap::new(),
        }
    }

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
            Place::Network(row) => {
                step_in(&NetworkRow::ALL, Some(row), direction).map(Place::Network)
            }
            Place::FactoryReset(button) => {
                step_in(&ResetButton::ALL, Some(button), direction).map(Place::FactoryReset)
            }
            Place::Sections
            | Place::Rows
            | Place::Controller(_)
            | Place::ControllerTest
            | Place::PlayerOrder
            | Place::Pairing
            | Place::StorageGames(_)
            | Place::KeptSaves(_)
            | Place::GamesDrive { .. }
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
        let rows = self.section.focusable_rows(conditions);
        let focused = self.focused.get(&self.section);
        rows.iter()
            .find(|&row| Some(row) >= focused)
            .or(rows.last())
            .copied()
    }

    /// Keeps the row that has the focus: neither a row that shows again nor a
    /// new first row takes it back. Without any row to focus, it goes back to the
    /// sections.
    pub(super) fn settle_row(&mut self, conditions: Conditions) {
        match self.row(conditions) {
            Some(row)
                if self.place != Place::Sections || self.focused.contains_key(&self.section) =>
            {
                self.focus(row);
            }
            None if self.place == Place::Rows => self.place = Place::Sections,
            _ => {}
        }
    }

    /// Moves up or down the navigation column; false at an end.
    pub(super) fn move_section(&mut self, direction: Direction, conditions: Conditions) -> bool {
        step_in(&Section::shown(conditions), Some(self.section), direction)
            .inspect(|&section| self.section = section)
            .is_some()
    }

    /// Moves up or down the section's rows; false at an end.
    pub(super) fn move_row(&mut self, direction: Direction, conditions: Conditions) -> bool {
        let rows = self.section.focusable_rows(conditions);
        step_in(&rows, self.row(conditions), direction)
            .inspect(|&row| self.focus(row))
            .is_some()
    }

    /// Gives the focus to a row of the section shown.
    pub(super) fn focus(&mut self, row: SettingsRow) {
        self.focused.insert(self.section, row);
    }

    /// Leaves a section that does not show any more for the next one, or else
    /// the one before it.
    pub(super) fn settle_section(&mut self, conditions: Conditions) {
        let shown = Section::shown(conditions);
        if !shown.contains(&self.section)
            && let Some(&section) = shown
                .iter()
                .find(|&&section| section > self.section)
                .or(shown.last())
        {
            self.section = section;
            self.place = Place::Sections;
        }
    }

    /// The place of the network focused last in the section.
    pub(super) fn focused_network(&self) -> Option<usize> {
        match self.focused.get(&Section::Network) {
            Some(SettingsRow::Network(network)) => Some(*network),
            _ => None,
        }
    }

    /// The row focused last in `section`.
    pub(super) fn focused_in(&self, section: Section) -> Option<SettingsRow> {
        self.focused.get(&section).copied()
    }

    /// The rows of `section` are listed anew: what was focused last there is at
    /// `row` now.
    pub(super) fn devices_listed(&mut self, section: Section, row: SettingsRow) {
        self.focused.insert(section, row);
    }

    /// The row focused last in Storage.
    pub(super) fn focused_in_storage(&self) -> Option<SettingsRow> {
        self.focused.get(&Section::Storage).copied()
    }

    /// The drives or the disks are listed anew: the one focused last is at `row`
    /// now.
    pub(super) fn storage_listed(&mut self, row: SettingsRow) {
        self.focused.insert(Section::Storage, row);
    }

    /// The networks are listed anew: the one focused last is at `row` now, if
    /// it still is.
    pub(super) fn networks_listed(&mut self, row: Option<usize>) {
        if self.focused_network().is_some() {
            match row {
                Some(row) => self.focus(SettingsRow::Network(row)),
                None => {
                    self.focused.remove(&Section::Network);
                }
            }
        }
    }

    /// The network at `gone` is listed no more: the focus stays on its row, or
    /// goes to the next one with the page of the network closed.
    pub(super) fn network_gone(&mut self, gone: usize) {
        if let Some(SettingsRow::Network(focused)) = self.focused.get_mut(&Section::Network) {
            if *focused > gone {
                *focused -= 1;
            } else if *focused == gone && matches!(self.place, Place::Network(_)) {
                self.place = Place::Rows;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Conditions = Conditions {
        screen_choice: true,
        can_sleep: true,
        volume: true,
        panel: true,
        screen_filled: false,
        wired: true,
        wifi: true,
        networks: Some(0),
        radio: true,
        bluetooth: true,
        airplane_mode: true,
        controllers: 0,
        foldable_keyboard: true,
        players: true,
        devices: 0,
        headphones: 0,
        games: true,
        kept_saves: true,
        places: true,
        drives: 0,
        disks: 0,
        charge_limit: true,
    };
    const FEW: Conditions = Conditions {
        screen_choice: false,
        can_sleep: false,
        volume: false,
        panel: false,
        screen_filled: false,
        wired: false,
        wifi: false,
        networks: None,
        radio: false,
        bluetooth: false,
        airplane_mode: false,
        controllers: 0,
        foldable_keyboard: false,
        players: false,
        devices: 0,
        headphones: 0,
        games: false,
        kept_saves: false,
        places: false,
        drives: 0,
        disks: 0,
        charge_limit: false,
    };

    #[test]
    fn rows_are_listed_by_section_in_their_order() {
        let mut screen = SettingsScreen::default();
        let mut listed = Vec::new();
        loop {
            let rows = screen.rows(ALL);
            assert!(!rows.is_empty(), "{:?} has a row", screen.section);
            listed.extend(rows);
            if !screen.move_section(Direction::Down, ALL) {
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
        assert!(screen.move_section(Direction::Down, FEW));
        assert_eq!(screen.row(FEW), Some(SettingsRow::InterfaceSounds));
        assert!(screen.move_section(Direction::Up, FEW));
        assert_eq!(screen.row(FEW), Some(SettingsRow::ReducedMotion));
        assert!(!screen.move_section(Direction::Up, FEW));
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
        preferences.change(SettingsRow::FoldedKeyboard, true);
        assert!(!preferences.turn_off_folded_keyboard);
        preferences.change(SettingsRow::FoldedKeyboard, false);
        preferences.change(SettingsRow::Vibration, true);
        assert_eq!(preferences, Preferences::default());
    }

    #[test]
    fn focus_leaves_the_screen_row_with_it() {
        let mut screen = SettingsScreen::default();
        while screen.row(ALL) != Some(SettingsRow::Screen) {
            assert!(screen.move_row(Direction::Down, ALL));
        }
        assert_eq!(screen.row(ALL), Some(SettingsRow::Screen));
        screen.settle_row(FEW);
        assert_eq!(screen.row(FEW), Some(SettingsRow::Picture));
        screen.settle_row(ALL);
        assert_eq!(screen.row(ALL), Some(SettingsRow::Picture));
    }
}
