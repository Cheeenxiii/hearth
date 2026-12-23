//! Airplane mode (`docs/design/content.md`, "Airplane mode"): it turns the
//! radios of the console off together, and back on.

use hearth_wireless::bluetooth::{self, Adapter};
use hearth_wireless::network as wireless;

use super::{Effect, NoticeKind, Shell, Subject};
use crate::settings::AirplaneMode;

/// What the console was last asked of its radios.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Radios {
    /// Whether Bluetooth is to be on; none before there is an adapter.
    bluetooth: Option<bool>,
    /// What Wi-Fi was asked to be, until it says that it is.
    wifi: Option<bool>,
}

impl Shell {
    pub fn airplane_mode(&self) -> bool {
        self.preferences.airplane.is_some()
    }

    /// Whether Bluetooth is to be on.
    pub fn bluetooth_wanted(&self) -> bool {
        self.preferences
            .airplane
            .is_none_or(|airplane| airplane.bluetooth)
    }

    pub fn has_bluetooth(&self) -> bool {
        self.no_controller.adapter() != Adapter::Absent
    }

    /// Whether the console has a radio for airplane mode to turn off.
    pub(super) fn has_radio(&self) -> bool {
        self.has_bluetooth() || self.networks.wifi().is_some()
    }

    /// Whether the player would be left without a way to act: the controller
    /// used last, or every one there is, needs Bluetooth.
    pub fn needs_bluetooth(&self) -> bool {
        self.no_controller
            .needs_bluetooth(self.active_controller().map(|active| active.id))
    }

    /// Whether Wi-Fi is on, or about to be.
    fn wifi_wanted(&self) -> bool {
        self.radios.wifi.unwrap_or_else(|| self.wifi_on())
    }

    fn ask_wifi(&mut self, on: bool) -> Effect {
        self.radios.wifi = Some(on);
        Effect::Network(wireless::Command::SetWifi(on))
    }

    /// Bluetooth stays on for the player who needs it. Wi-Fi goes off in
    /// `follow_radios`.
    pub(super) fn switch_airplane_mode(&mut self) -> Vec<Effect> {
        let left = self.preferences.airplane.take();
        let mut effects = Vec::new();
        match left {
            Some(airplane) if airplane.restores_wifi && !self.wifi_wanted() => {
                effects.push(self.ask_wifi(true));
            }
            Some(_) => {}
            None => {
                self.preferences.airplane = Some(AirplaneMode {
                    wifi: false,
                    restores_wifi: false,
                    bluetooth: self.needs_bluetooth(),
                });
            }
        }
        effects.push(Effect::StoreSettings);
        effects
    }

    /// Switches Bluetooth, in airplane mode only.
    pub(super) fn switch_bluetooth(&mut self) -> Vec<Effect> {
        let needed = self.needs_bluetooth();
        let Some(airplane) = &mut self.preferences.airplane else {
            return Vec::new();
        };
        if airplane.bluetooth && needed {
            self.notify(NoticeKind::BluetoothNeeded, Subject::Console);
            return Vec::new();
        }
        airplane.bluetooth = !airplane.bluetooth;
        vec![Effect::StoreSettings]
    }

    /// The player switches Wi-Fi: airplane mode leaves it so.
    pub(super) fn turn_wifi(&mut self, on: bool) -> Vec<Effect> {
        let mut effects = vec![self.ask_wifi(on)];
        if let Some(airplane) = &mut self.preferences.airplane {
            airplane.wifi = on;
            airplane.restores_wifi = false;
            effects.push(Effect::StoreSettings);
        }
        effects
    }

    /// Brings the radios to what airplane mode asks, those that come while it
    /// is on included. Without anything to drive the interface, Bluetooth
    /// comes back on: a wireless controller may be the only one left.
    pub(super) fn follow_radios(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        if self.networks.wifi().is_none() || self.radios.wifi == Some(self.wifi_on()) {
            self.radios.wifi = None;
        }
        let wifi = self.wifi_wanted();
        if let Some(airplane) = &mut self.preferences.airplane {
            let bluetooth_back = self.no_controller.is_listening() && !airplane.bluetooth;
            airplane.bluetooth |= bluetooth_back;
            let wifi_off = wifi && !airplane.wifi;
            airplane.restores_wifi |= wifi_off;
            if wifi_off {
                effects.push(self.ask_wifi(false));
            }
            if bluetooth_back || wifi_off {
                effects.push(Effect::StoreSettings);
            }
        }
        let bluetooth = self.bluetooth_wanted();
        if self.has_bluetooth() && self.radios.bluetooth != Some(bluetooth) {
            self.radios.bluetooth = Some(bluetooth);
            effects.push(Effect::Bluetooth(bluetooth::Command::SetPower(bluetooth)));
        }
        effects
    }
}
