//! The part of the view that shows the devices paired over Bluetooth, those
//! found, and airplane mode (`docs/design/content.md`, "Controllers", "Sound"
//! and "Airplane mode").

use cxx_qt_lib::{QList, QString, QVariant};
use hearth_wireless::bluetooth::{Code, Device, Kind};

use crate::bridge::controller::ffi;
use crate::controller::{ShellController, maps, optional_index};
use crate::state::{Pairable, PairingHint, Shell};

#[derive(Clone, PartialEq)]
pub struct DevicesView {
    airplane_mode: bool,
    bluetooth_on: bool,
    bluetooth_needed: bool,
    paired: Vec<PairedView>,
    headphones: Vec<PairedView>,
    /// None while the page that pairs is closed.
    pairing: Option<PairingView>,
    /// The device whose pairing asks for a code; none without one.
    coded: Option<CodedView>,
}

#[derive(Clone, PartialEq)]
struct PairedView {
    name: String,
    kind: ffi::DeviceKind,
    connected: bool,
    /// 0 for a device that is no player's.
    player: u32,
}

#[derive(Clone, PartialEq)]
struct PairingView {
    found: Vec<FoundView>,
    focus: i32,
    hint: ffi::PairingHint,
}

#[derive(Clone, PartialEq)]
struct FoundView {
    name: String,
    kind: ffi::DeviceKind,
    state: ffi::FoundState,
}

#[derive(Clone, PartialEq)]
struct CodedView {
    device: String,
    code: Code,
}

impl DevicesView {
    pub fn of(shell: &Shell) -> Self {
        let paired = |device: &Device| PairedView {
            name: device.name.clone(),
            kind: device_kind(device.kind),
            connected: device.connected,
            player: shell.player_of(device).unwrap_or_default(),
        };
        Self {
            airplane_mode: shell.airplane_mode(),
            bluetooth_on: shell.bluetooth_wanted(),
            bluetooth_needed: shell.bluetooth_wanted() && shell.needs_bluetooth(),
            paired: shell.paired_devices().map(paired).collect(),
            headphones: shell.paired_headphones().map(paired).collect(),
            pairing: shell.pairing_hint().map(|hint| PairingView {
                found: shell
                    .found_devices()
                    .map(|(device, state)| FoundView {
                        name: device.name.clone(),
                        kind: device_kind(device.kind),
                        state: found_state(state),
                    })
                    .collect(),
                focus: optional_index(shell.focused_found()),
                hint: pairing_hint(hint),
            }),
            coded: shell.pairing_code().map(|(device, code)| CodedView {
                device: device.name.clone(),
                code: code.clone(),
            }),
        }
    }
}

fn device_kind(kind: Kind) -> ffi::DeviceKind {
    match kind {
        Kind::Gamepad => ffi::DeviceKind::GamepadDevice,
        Kind::Keyboard => ffi::DeviceKind::KeyboardDevice,
        Kind::Audio => ffi::DeviceKind::AudioDevice,
    }
}

fn paired_maps(devices: &[PairedView]) -> QList<QVariant> {
    maps(devices.iter().map(|device| {
        [
            ("name", QVariant::from(&QString::from(device.name.as_str()))),
            ("kind", QVariant::from(&device.kind.repr)),
            ("connected", QVariant::from(&device.connected)),
            ("player", QVariant::from(&device.player)),
        ]
    }))
}

fn found_state(state: Pairable) -> ffi::FoundState {
    match state {
        Pairable::Ready => ffi::FoundState::ReadyDevice,
        Pairable::Connecting => ffi::FoundState::ConnectingDevice,
        Pairable::Waits => ffi::FoundState::WaitingDevice,
        Pairable::Failed => ffi::FoundState::FailedDevice,
    }
}

fn pairing_hint(hint: PairingHint) -> ffi::PairingHint {
    match hint {
        PairingHint::Searching => ffi::PairingHint::SearchingDevices,
        PairingHint::NothingFound => ffi::PairingHint::NoDeviceFound,
        PairingHint::TryAgain => ffi::PairingHint::TryDeviceAgain,
        PairingHint::Blocked => ffi::PairingHint::BluetoothBlocked,
        PairingHint::CannotSearch => ffi::PairingHint::CannotSearchDevices,
    }
}

impl ShellController {
    pub(crate) fn airplane_mode(&self) -> bool {
        self.devices_view().airplane_mode
    }

    pub(crate) fn bluetooth_on(&self) -> bool {
        self.devices_view().bluetooth_on
    }

    pub(crate) fn bluetooth_needed(&self) -> bool {
        self.devices_view().bluetooth_needed
    }

    pub(crate) fn devices(&self) -> QList<QVariant> {
        paired_maps(&self.devices_view().paired)
    }

    pub(crate) fn headphones(&self) -> QList<QVariant> {
        paired_maps(&self.devices_view().headphones)
    }

    pub(crate) fn found_devices(&self) -> QList<QVariant> {
        let pairing = self.devices_view().pairing.iter();
        maps(pairing.flat_map(|pairing| &pairing.found).map(|device| {
            [
                ("name", QVariant::from(&QString::from(device.name.as_str()))),
                ("kind", QVariant::from(&device.kind.repr)),
                ("state", QVariant::from(&device.state.repr)),
            ]
        }))
    }

    pub(crate) fn found_focus(&self) -> i32 {
        let pairing = self.devices_view().pairing.as_ref();
        pairing.map_or(-1, |pairing| pairing.focus)
    }

    pub(crate) fn pairing_hint(&self) -> ffi::PairingHint {
        let pairing = self.devices_view().pairing.as_ref();
        pairing.map_or(ffi::PairingHint::SearchingDevices, |pairing| pairing.hint)
    }

    pub(crate) fn coded_device(&self) -> QString {
        let coded = self.devices_view().coded.as_ref();
        QString::from(coded.map_or("", |coded| coded.device.as_str()))
    }

    pub(crate) fn pairing_code(&self) -> QString {
        let coded = self.devices_view().coded.as_ref();
        QString::from(coded.map_or("", |coded| coded.code.as_str()))
    }
}
