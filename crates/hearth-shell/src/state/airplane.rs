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
    /// Wi-Fi is to turn off, and has yet to say so.
    wifi_off_asked: bool,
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

    /// Bluetooth stays on for the player who needs it. Wi-Fi goes off in
    /// `follow_radios`.
    pub(super) fn switch_airplane_mode(&mut self) -> Vec<Effect> {
        let left = self.preferences.airplane.take();
        let mut effects = Vec::new();
        match left {
            Some(airplane) if airplane.restores_wifi && !self.wifi_on() => {
                effects.push(Effect::Network(wireless::Command::SetWifi(true)));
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
    pub(super) fn keep_wifi(&mut self, on: bool) -> Option<Effect> {
        let airplane = self.preferences.airplane.as_mut()?;
        airplane.wifi = on;
        Some(Effect::StoreSettings)
    }

    /// Brings the radios to what airplane mode asks, those that come while it
    /// is on included. Without anything to drive the interface, Bluetooth
    /// comes back on: a wireless controller may be the only one left.
    pub(super) fn follow_radios(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        let on = self.wifi_on();
        self.radios.wifi_off_asked &= on;
        if let Some(airplane) = &mut self.preferences.airplane {
            let mut changed = false;
            if self.no_controller.is_listening() && !airplane.bluetooth {
                airplane.bluetooth = true;
                changed = true;
            }
            if on && !airplane.wifi && !self.radios.wifi_off_asked {
                self.radios.wifi_off_asked = true;
                airplane.restores_wifi = true;
                changed = true;
                effects.push(Effect::Network(wireless::Command::SetWifi(false)));
            }
            if changed {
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
