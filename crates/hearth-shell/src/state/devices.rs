//! The devices of Settings: in Controllers, the controllers connected, and the
//! controllers and the keyboards paired over Bluetooth; in Sound, the
//! headphones; and the page that pairs one (`docs/design/content.md`,
//! "Controllers" and "Sound"; `docs/design/feedback.md`, "Bluetooth pairing").

use hearth_design::sounds::Sound;
use hearth_wireless::bluetooth::{Code, Command, Device, DeviceId, Event, Failure, Kind};

use super::{
    Confirm, Controller, ControllerRow, Direction, Effect, NoticeKind, Place, Screen, Section,
    SettingsRow, Shell, Sleep, Subject, bluetooth_effects,
};

/// Without a device found after this long, the page tells how to be found; the
/// search goes on.
pub const NOTHING_FOUND_MS: u64 = 30_000;

/// What the page that pairs shows, while it is open.
#[derive(Debug, Clone, Default)]
pub(super) struct Pairing {
    since_ms: u64,
    rows: Vec<Device>,
    focused: Option<DeviceId>,
    /// The device that connects.
    connecting: Option<DeviceId>,
    failed: Option<DeviceId>,
    /// The code to compare or to type, while its dialog shows.
    code: Option<Code>,
}

/// What a row of a section with devices stands for, wherever it is listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Listed {
    Controller(u32),
    Device(DeviceId),
}

/// What the line under the devices found says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingHint {
    Searching,
    /// Nothing is found after a while.
    NothingFound,
    /// The device focused could not be paired.
    TryAgain,
    /// A switch of the device keeps Bluetooth off.
    Blocked,
    CannotSearch,
}

/// What a device found is to the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pairable {
    Ready,
    Connecting,
    /// It waits for the one that connects.
    Waits,
    Failed,
}

/// The sections that list devices.
const DEVICE_SECTIONS: [Section; 2] = [Section::Sound, Section::Controllers];

/// The section that pairs `device` and lists it.
fn section_of(device: &Device) -> Section {
    match device.kind {
        Kind::Gamepad | Kind::Keyboard => Section::Controllers,
        Kind::Audio => Section::Sound,
    }
}

impl Pairing {
    fn focused_row(&self) -> Option<usize> {
        let focused = self.focused.as_ref()?;
        self.rows.iter().position(|row| row.id == *focused)
    }

    /// Takes in the devices found. The focus stays on its device; when that is
    /// gone, it goes to the next one, or else to the one before it.
    fn list(&mut self, found: Vec<Device>) {
        let row = self.focused_row().unwrap_or_default();
        self.rows = found;
        if self.focused_row().is_none() {
            let row = row.min(self.rows.len().saturating_sub(1));
            self.focused = self.rows.get(row).map(|device| device.id.clone());
        }
    }

    fn state(&self, device: &DeviceId) -> Pairable {
        match &self.connecting {
            Some(connecting) if connecting == device => Pairable::Connecting,
            Some(_) => Pairable::Waits,
            None if self.failed.as_ref() == Some(device) => Pairable::Failed,
            None => Pairable::Ready,
        }
    }

    /// Hashes what tells where the player is, without the clock.
    #[cfg(test)]
    pub(super) fn hash_place(&self, now_ms: u64, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        let rows: Vec<_> = self.rows.iter().map(|row| &row.id).collect();
        let nothing_found = rows.is_empty() && now_ms >= self.since_ms + NOTHING_FOUND_MS;
        (rows, &self.focused, &self.connecting, &self.failed).hash(hasher);
        (self.code.is_some(), nothing_found).hash(hasher);
    }
}

impl Shell {
    /// The controllers and the keyboards paired, by name.
    pub fn paired_devices(&self) -> impl Iterator<Item = &Device> {
        self.paired_in(Section::Controllers)
    }

    /// The headphones and the speakers paired, by name.
    pub fn paired_headphones(&self) -> impl Iterator<Item = &Device> {
        self.paired_in(Section::Sound)
    }

    fn paired_in(&self, section: Section) -> impl Iterator<Item = &Device> {
        self.no_controller
            .paired()
            .iter()
            .filter(move |device| device.trusted && section_of(device) == section)
    }

    /// The controllers connected otherwise than as a paired device, in player
    /// order.
    pub fn unpaired_controllers(&self) -> impl Iterator<Item = &Controller> {
        self.controllers.as_slice().iter().filter(|controller| {
            !self
                .paired_devices()
                .any(|device| controller.address.as_ref() == Some(&device.address))
        })
    }

    /// The controller that `device` is while it is connected.
    fn controller_of(&self, device: &Device) -> Option<&Controller> {
        self.controllers
            .as_slice()
            .iter()
            .find(|controller| controller.address.as_ref() == Some(&device.address))
    }

    /// The player number of a device that is a connected controller.
    pub fn player_of(&self, device: &Device) -> Option<u32> {
        self.controller_of(device)
            .map(|controller| controller.number)
    }

    /// The battery of a controller, in percent, if it tells it.
    pub fn battery_of(&self, controller: &Controller) -> Option<u8> {
        self.controller_batteries
            .iter()
            .find(|battery| battery.is_of(controller))
            .map(|battery| battery.percent)
    }

    /// The device of the focused row, which is that of the page open from it.
    pub fn focused_device(&self) -> Option<&Device> {
        self.last_device(self.settings_screen.section())
            .filter(|_| self.bluetooth_wanted())
    }

    /// The controller of the focused row, or that its device is.
    pub fn focused_controller(&self) -> Option<&Controller> {
        let section = self.settings_screen.section();
        match self.settings_screen.focused_in(section)? {
            SettingsRow::Controller(row) => self.unpaired_controllers().nth(row),
            _ => self
                .focused_device()
                .and_then(|device| self.controller_of(device)),
        }
    }

    /// The rows of the page open from the focused row.
    pub fn controller_rows(&self) -> Vec<ControllerRow> {
        let test = self.focused_controller().map(|_| ControllerRow::Test);
        let forget = self.focused_device().map(|_| ControllerRow::Forget);
        test.into_iter().chain(forget).collect()
    }

    /// The device focused last in `section`, even while its row is hidden.
    fn last_device(&self, section: Section) -> Option<&Device> {
        match self.settings_screen.focused_in(section)? {
            SettingsRow::Device(row) => self.paired_devices().nth(row),
            SettingsRow::Headphones(row) => self.paired_headphones().nth(row),
            _ => None,
        }
    }

    /// What the row focused last in each section stands for, but for a row that
    /// is neither a controller nor a device.
    pub(super) fn last_listed(&self) -> Vec<(Section, Listed)> {
        DEVICE_SECTIONS
            .into_iter()
            .filter_map(|section| Some((section, self.last_listed_in(section)?)))
            .collect()
    }

    fn last_listed_in(&self, section: Section) -> Option<Listed> {
        match self.settings_screen.focused_in(section)? {
            SettingsRow::Controller(row) => self
                .unpaired_controllers()
                .nth(row)
                .map(|controller| Listed::Controller(controller.id)),
            _ => self
                .last_device(section)
                .map(|device| Listed::Device(device.id.clone())),
        }
    }

    /// The row of `section` that stands for `listed` now: a controller just
    /// paired is a device.
    fn row_of(&self, section: Section, listed: &Listed) -> Option<SettingsRow> {
        match listed {
            Listed::Controller(id) => self
                .unpaired_controllers()
                .position(|controller| controller.id == *id)
                .map(SettingsRow::Controller)
                .or_else(|| {
                    self.paired_devices()
                        .position(|device| {
                            self.controller_of(device)
                                .is_some_and(|controller| controller.id == *id)
                        })
                        .map(SettingsRow::Device)
                }),
            Listed::Device(id) => self
                .paired_in(section)
                .position(|device| device.id == *id)
                .map(match section {
                    Section::Sound => SettingsRow::Headphones,
                    _ => SettingsRow::Device,
                }),
        }
    }

    /// The devices found, in the order of their rows, while the page that
    /// pairs is open.
    pub fn found_devices(&self) -> impl Iterator<Item = (&Device, Pairable)> {
        self.pairing
            .iter()
            .flat_map(|pairing| pairing.rows.iter().map(|row| (row, pairing.state(&row.id))))
    }

    pub fn focused_found(&self) -> Option<usize> {
        self.pairing.as_ref()?.focused_row()
    }

    pub fn pairing_hint(&self) -> Option<PairingHint> {
        let pairing = self.pairing.as_ref()?;
        Some(match self.no_controller.search_failure() {
            Some(Failure::Blocked) => PairingHint::Blocked,
            Some(_) => PairingHint::CannotSearch,
            None if pairing.failed.is_some() && pairing.failed == pairing.focused => {
                PairingHint::TryAgain
            }
            None if pairing.rows.is_empty()
                && self.now_ms >= pairing.since_ms + NOTHING_FOUND_MS =>
            {
                PairingHint::NothingFound
            }
            None => PairingHint::Searching,
        })
    }

    /// The device that connects, and the code of its pairing while its dialog
    /// shows.
    pub fn pairing_code(&self) -> Option<(&Device, &Code)> {
        let pairing = self.pairing.as_ref()?;
        let connecting = pairing.connecting.as_ref()?;
        let device = pairing.rows.iter().find(|row| row.id == *connecting)?;
        Some((device, pairing.code.as_ref()?))
    }

    /// Whether `event` is about the pairing that the player asked for.
    fn is_chosen(&self, event: &Event) -> bool {
        let (Event::PairingStarted(device) | Event::PairingEnded { device, .. }) = event else {
            return false;
        };
        self.pairing
            .as_ref()
            .is_some_and(|pairing| pairing.connecting.as_ref() == Some(device))
    }

    pub(super) fn bluetooth_event(&mut self, event: Event) -> Vec<Effect> {
        if self.is_chosen(&event) {
            if let Event::PairingEnded { device, result } = event {
                self.pairing_ended(device, result);
            }
            return Vec::new();
        }
        match &event {
            Event::Confirm { device, code } => {
                self.show_code(&device.id, code, Confirm::CompareCode);
            }
            Event::ShowCode { device, code } => {
                self.show_code(&device.id, code, Confirm::TypeCode);
            }
            Event::CodeWithdrawn => self.close_code(),
            Event::ForgetFailed { .. } => {
                self.notify(NoticeKind::DeviceNotForgotten, Subject::Console);
            }
            _ => {}
        }
        if self.no_controller.finds_gamepad(&event) {
            self.idle.activity(self.now_ms);
        }
        let listed = self.last_listed();
        let command = self.no_controller.bluetooth(event, self.now_ms);
        self.listed_anew(&listed);
        self.controllers_changed();
        command.map(Effect::Bluetooth).into_iter().collect()
    }

    /// What was focused in each section keeps the focus wherever it is listed
    /// now. When it is not any more, its page closes, and the next row takes
    /// the focus.
    pub(super) fn listed_anew(&mut self, focused: &[(Section, Listed)]) {
        for (section, listed) in focused {
            if let Some(row) = self.row_of(*section, listed) {
                self.settings_screen.devices_listed(*section, row);
            } else if self.settings_screen.section() == *section {
                // A was for what went.
                self.swallow_settings_accept();
                self.close_device_page();
            }
        }
    }

    /// Opens the page of the focused row.
    pub(super) fn open_device_page(&mut self) {
        if let Some(&row) = self.controller_rows().first() {
            self.settings_screen.place = Place::Controller(row);
            self.stop_repeat();
        }
    }

    /// The focus leaves a row of the page that goes, and the page closes with
    /// its last one.
    fn settle_device_page(&mut self) {
        let place = self.settings_screen.place();
        let row = match place {
            Place::Controller(row) => row,
            Place::ControllerTest => ControllerRow::Test,
            _ => return,
        };
        let rows = self.controller_rows();
        if rows.contains(&row) {
            return;
        }
        self.swallow_settings_accept();
        match rows.first() {
            Some(&row) => self.settings_screen.place = Place::Controller(row),
            None => self.close_device_page(),
        }
    }

    /// Ignores A for a moment, unless something in front of Settings takes it.
    pub(super) fn swallow_settings_accept(&mut self) {
        if matches!(self.screen, Screen::Settings { .. }) && !self.system_layer_open() {
            self.swallow_accept();
        }
    }

    fn close_device_page(&mut self) {
        let place = self.settings_screen.place();
        if !matches!(place, Place::Controller(_) | Place::ControllerTest) {
            return;
        }
        self.settings_screen.place = Place::Rows;
        if self.settings_dialog() == Some(Confirm::ForgetDevice) {
            self.show_settings_dialog(None);
        }
    }

    fn show_code(&mut self, device: &DeviceId, code: &Code, dialog: Confirm) {
        if let Some(pairing) = &mut self.pairing
            && pairing.connecting.as_ref() == Some(device)
        {
            pairing.code = Some(code.clone());
            self.show_settings_dialog(Some(dialog));
        }
    }

    fn close_code(&mut self) {
        if let Some(pairing) = &mut self.pairing
            && pairing.code.take().is_some()
        {
            self.show_settings_dialog(None);
        }
    }

    /// The row of a device just paired takes the focus.
    fn pairing_ended(&mut self, device: DeviceId, result: Result<(), Failure>) {
        self.close_code();
        // A was for what showed before.
        self.swallow_settings_accept();
        let Some(pairing) = &mut self.pairing else {
            return;
        };
        pairing.connecting = None;
        match result {
            Ok(()) => {
                self.settings_screen.place = Place::Rows;
                let section = self.settings_screen.section();
                if let Some(row) = self.row_of(section, &Listed::Device(device)) {
                    self.settings_screen.focus(row);
                }
            }
            Err(Failure::Cancelled) => {}
            Err(_) => {
                pairing.failed = Some(device);
                self.sound = Some(Sound::Error);
            }
        }
    }

    /// A on "Pair a controller" or "Pair headphones".
    pub(super) fn act_pair(&mut self) -> Vec<Effect> {
        if self.bluetooth_wanted() {
            self.settings_screen.place = Place::Pairing;
            self.stop_repeat();
        } else {
            self.notify(NoticeKind::BluetoothOff, Subject::Console);
        }
        Vec::new()
    }

    /// Moves among the devices found; false at an end.
    pub(super) fn move_among_found(&mut self, direction: Direction) -> bool {
        let Some(pairing) = &mut self.pairing else {
            return false;
        };
        let next = pairing.focused_row().and_then(|row| match direction {
            Direction::Up => row.checked_sub(1),
            Direction::Down => Some(row + 1),
            Direction::Left | Direction::Right => None,
        });
        match next.and_then(|row| pairing.rows.get(row)) {
            Some(device) => {
                pairing.focused = Some(device.id.clone());
                true
            }
            None => false,
        }
    }

    /// A on a device found. One device pairs at a time.
    pub(super) fn pair_focused(&mut self) -> Vec<Effect> {
        let Some(pairing) = &mut self.pairing else {
            return Vec::new();
        };
        let Some(device) = pairing.focused.clone() else {
            return Vec::new();
        };
        match pairing.state(&device) {
            Pairable::Ready | Pairable::Failed => {
                pairing.failed = None;
                pairing.connecting = Some(device.clone());
                vec![Effect::Bluetooth(Command::Pair(device))]
            }
            Pairable::Connecting => {
                self.notify(NoticeKind::DeviceConnecting, Subject::Console);
                Vec::new()
            }
            Pairable::Waits => {
                self.notify(NoticeKind::WaitForDevice, Subject::Console);
                Vec::new()
            }
        }
    }

    /// The player says that the device shows the same code.
    pub(super) fn confirm_code(&mut self) -> Vec<Effect> {
        self.show_settings_dialog(None);
        let Some(pairing) = &mut self.pairing else {
            return Vec::new();
        };
        pairing.code = None;
        let device = pairing.connecting.clone();
        device
            .map(|device| Effect::Bluetooth(Command::Confirm(device)))
            .into_iter()
            .collect()
    }

    pub(super) fn forget_device(&mut self) -> Vec<Effect> {
        self.show_settings_dialog(None);
        self.settings_screen.place = Place::Rows;
        self.focused_device()
            .map(|device| Effect::Bluetooth(Command::Forget(device.id.clone())))
            .into_iter()
            .collect()
    }

    /// Follows the pages of the controllers and of the devices after anything
    /// happened: that of one closes with its row, the search and a pairing end
    /// with the page that pairs, and a pairing with the dialog of its code.
    pub(super) fn follow_devices(&mut self) -> Vec<Effect> {
        self.settle_device_page();
        let mut open = self.settings_open() && self.settings_screen.place() == Place::Pairing;
        if open && !(self.has_bluetooth() && self.bluetooth_wanted()) {
            self.settings_screen.place = Place::Rows;
            open = false;
        }
        let mut commands = Vec::new();
        if !open {
            if let Some(pairing) = self.pairing.take() {
                if self.settings_dialog().is_some_and(Confirm::is_about_code) {
                    self.show_settings_dialog(None);
                }
                commands.extend(pairing.connecting.map(Command::CancelPairing));
                commands.push(Command::StopSearch);
            }
            return bluetooth_effects(commands);
        }
        let now_ms = self.now_ms;
        let code_shows = self.settings_dialog().is_some_and(Confirm::is_about_code);
        let pairing = self.pairing.get_or_insert_with(|| {
            commands.push(Command::StartSearch);
            Pairing {
                since_ms: now_ms,
                ..Pairing::default()
            }
        });
        if !code_shows && pairing.code.take().is_some() {
            commands.extend(pairing.connecting.clone().map(Command::CancelPairing));
        }
        let focused = pairing.focused.clone();
        let section = self.settings_screen.section();
        let found = self.no_controller.found().iter();
        pairing.list(
            found
                .filter(|device| section_of(device) == section)
                .cloned()
                .collect(),
        );
        if focused.is_some() && pairing.focused != focused {
            // A was for the device that went.
            self.swallow_settings_accept();
        }
        bluetooth_effects(commands)
    }

    pub(super) fn pairing_deadline_ms(&self) -> Option<u64> {
        self.pairing
            .as_ref()
            .map(|pairing| pairing.since_ms + NOTHING_FOUND_MS)
            .filter(|&deadline| deadline > self.now_ms && self.sleep != Sleep::Asleep)
    }
}
