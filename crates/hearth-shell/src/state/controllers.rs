//! The connected controllers, as the compositor reports them (ADR 0023).
//!
//! The compositor's events describe one change at a time and close each
//! change with `controllers_done`; between two of them, two controllers may
//! hold the same player number. The events are gathered as they come and
//! the players published only on `Done`, so the view never shows a number
//! twice.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hearth_games::ButtonMarks;

/// The `hearth_shell_v1` and `hearth_controller_v1` events the shell acts
/// on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControllerEvent {
    /// `hearth_shell_v1.controller`.
    Connected { id: u32 },
    /// `hearth_controller_v1.name`.
    Named { id: u32, name: String },
    /// `hearth_controller_v1.connection`.
    Connection { id: u32, connection: Connection },
    /// `hearth_controller_v1.device`.
    Device { id: u32, syspath: PathBuf },
    /// Its Bluetooth address, read from the device it names, once known.
    Address { id: u32, address: String },
    /// `hearth_controller_v1.button_labels`.
    Marks { id: u32, marks: ButtonMarks },
    /// `hearth_controller_v1.player`.
    Player { id: u32, number: u32 },
    /// `hearth_controller_v1.active`.
    Active { id: u32 },
    /// `hearth_controller_v1.removed`.
    Removed { id: u32 },
    /// `hearth_shell_v1.controllers_done`.
    Done,
}

/// How a controller is connected.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Connection {
    #[default]
    Unknown,
    /// Part of the console.
    BuiltIn,
    Usb,
    Bluetooth,
    /// Of another device, on which the player of this console plays.
    Remote,
    /// Of the console of a player who joined the game.
    Guest,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Controller {
    pub id: u32,
    /// The player number, from 1.
    pub number: u32,
    /// The name the device reports.
    pub name: String,
    pub connection: Connection,
    /// Its device in sysfs; empty when unknown.
    pub syspath: PathBuf,
    /// Of its Bluetooth device, in lower case.
    pub address: Option<String>,
    /// Those on its face buttons.
    pub marks: ButtonMarks,
}

/// The battery of a controller, as UPower describes it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControllerBattery {
    /// Its device in sysfs; empty for one that BlueZ reads.
    pub syspath: PathBuf,
    /// The serial number, which is the Bluetooth address for one that BlueZ
    /// reads.
    pub serial: String,
    pub percent: u8,
}

impl ControllerBattery {
    pub(super) fn is_of(&self, controller: &Controller) -> bool {
        let below = self.syspath.strip_prefix(&controller.syspath);
        !controller.syspath.as_os_str().is_empty()
            && below.is_ok_and(|below| below.parent() == Some(Path::new("power_supply")))
            || controller
                .address
                .as_ref()
                .is_some_and(|address| self.serial.eq_ignore_ascii_case(address))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Controllers {
    /// Each connected controller, by id, as the events received so far give
    /// it; its number is 0 until its first `Player`.
    pending: BTreeMap<u32, Controller>,
    /// The controllers in player order, as of the last `Done`.
    published: Vec<Controller>,
    /// The one whose input reached the shell last, while connected.
    active: Option<u32>,
}

impl Controllers {
    pub fn apply(&mut self, event: ControllerEvent) {
        match event {
            ControllerEvent::Connected { id } => {
                let controller = Controller {
                    id,
                    ..Controller::default()
                };
                self.pending.insert(id, controller);
            }
            ControllerEvent::Named { id, name } => {
                if let Some(controller) = self.pending.get_mut(&id) {
                    controller.name = name;
                }
            }
            ControllerEvent::Connection { id, connection } => {
                if let Some(controller) = self.pending.get_mut(&id) {
                    controller.connection = connection;
                }
            }
            ControllerEvent::Device { id, syspath } => {
                if let Some(controller) = self.pending.get_mut(&id) {
                    controller.syspath = syspath;
                }
            }
            ControllerEvent::Marks { id, marks } => {
                if let Some(controller) = self.pending.get_mut(&id) {
                    controller.marks = marks;
                }
            }
            ControllerEvent::Address { id, address } => {
                if let Some(controller) = self.pending.get_mut(&id) {
                    controller.address = Some(address);
                }
            }
            ControllerEvent::Player { id, number } => {
                if let Some(controller) = self.pending.get_mut(&id) {
                    controller.number = number;
                }
            }
            ControllerEvent::Active { id } => self.active = Some(id),
            ControllerEvent::Removed { id } => {
                self.pending.remove(&id);
                self.active.take_if(|active| *active == id);
            }
            ControllerEvent::Done => {
                self.published = self
                    .pending
                    .values()
                    .filter(|controller| controller.number > 0)
                    .cloned()
                    .collect();
                self.published.sort_by_key(|controller| controller.number);
            }
        }
    }

    /// The connected controllers, in player order.
    pub fn as_slice(&self) -> &[Controller] {
        &self.published
    }

    /// The player numbers of the connected controllers, in order.
    pub fn players(&self) -> Vec<u32> {
        self.published
            .iter()
            .map(|controller| controller.number)
            .collect()
    }

    /// Their ids, in player order.
    pub fn ids(&self) -> Vec<u32> {
        self.published
            .iter()
            .map(|controller| controller.id)
            .collect()
    }

    /// Whether the controller `id` is there, also before the change that
    /// brought or took it is complete.
    pub fn is_connected(&self, id: u32) -> bool {
        self.pending.contains_key(&id)
    }

    /// The controller of the last press; none if it is gone, or if a
    /// keyboard alone was used.
    pub fn active(&self) -> Option<u32> {
        self.active
            .filter(|id| self.published.iter().any(|known| known.id == *id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_show_once_a_change_is_complete() {
        let mut controllers = Controllers::default();
        controllers.apply(ControllerEvent::Connected { id: 4 });
        controllers.apply(ControllerEvent::Player { id: 4, number: 1 });
        assert_eq!(controllers.players(), [] as [u32; 0]);
        controllers.apply(ControllerEvent::Done);
        assert_eq!(controllers.players(), [1]);

        controllers.apply(ControllerEvent::Connected { id: 7 });
        controllers.apply(ControllerEvent::Player { id: 7, number: 2 });
        controllers.apply(ControllerEvent::Done);
        assert_eq!(controllers.players(), [1, 2]);
    }

    #[test]
    fn a_removal_and_its_renumbering_show_together() {
        let mut controllers = Controllers::default();
        for (id, number) in [(1, 1), (2, 2), (3, 3)] {
            controllers.apply(ControllerEvent::Connected { id });
            controllers.apply(ControllerEvent::Player { id, number });
        }
        controllers.apply(ControllerEvent::Done);
        controllers.apply(ControllerEvent::Removed { id: 1 });
        controllers.apply(ControllerEvent::Player { id: 2, number: 1 });
        assert_eq!(controllers.players(), [1, 2, 3]);
        controllers.apply(ControllerEvent::Player { id: 3, number: 2 });
        controllers.apply(ControllerEvent::Done);
        assert_eq!(controllers.players(), [1, 2]);
    }

    #[test]
    fn a_number_freed_during_a_game_stays_free() {
        let mut controllers = Controllers::default();
        for (id, number) in [(1, 1), (2, 2)] {
            controllers.apply(ControllerEvent::Connected { id });
            controllers.apply(ControllerEvent::Player { id, number });
        }
        controllers.apply(ControllerEvent::Done);
        controllers.apply(ControllerEvent::Removed { id: 1 });
        controllers.apply(ControllerEvent::Done);
        assert_eq!(controllers.players(), [2]);
    }

    #[test]
    fn events_for_an_unknown_controller_change_nothing() {
        let mut controllers = Controllers::default();
        controllers.apply(ControllerEvent::Player { id: 9, number: 1 });
        controllers.apply(ControllerEvent::Removed { id: 9 });
        controllers.apply(ControllerEvent::Done);
        assert_eq!(controllers.players(), [] as [u32; 0]);
    }

    #[test]
    fn a_controller_has_its_name_and_connection_once_a_change_is_complete() {
        let mut controllers = Controllers::default();
        controllers.apply(ControllerEvent::Connected { id: 4 });
        controllers.apply(ControllerEvent::Named {
            id: 4,
            name: "Xbox Wireless Controller".into(),
        });
        controllers.apply(ControllerEvent::Connection {
            id: 4,
            connection: Connection::Usb,
        });
        controllers.apply(ControllerEvent::Player { id: 4, number: 1 });
        assert_eq!(controllers.as_slice(), []);
        controllers.apply(ControllerEvent::Done);
        let controller = Controller {
            id: 4,
            number: 1,
            name: "Xbox Wireless Controller".into(),
            connection: Connection::Usb,
            ..Controller::default()
        };
        assert_eq!(controllers.as_slice(), [controller]);
    }

    #[test]
    fn a_battery_is_that_of_the_controller_whose_device_or_address_it_has() {
        let hid = "/sys/devices/virtual/misc/uhid/0005:045E:0B13.0002";
        let controller = Controller {
            syspath: hid.into(),
            address: Some("aa:bb:cc:dd:ee:ff".into()),
            ..Controller::default()
        };
        let battery = |syspath: &str, serial: &str| ControllerBattery {
            syspath: syspath.into(),
            serial: serial.into(),
            percent: 80,
        };
        assert!(battery(&format!("{hid}/power_supply/xpadneo"), "").is_of(&controller));
        assert!(battery("", "AA:BB:CC:DD:EE:FF").is_of(&controller));
        assert!(!battery(&format!("{hid}/child/power_supply/other"), "").is_of(&controller));
        assert!(!battery("", "11:22:33:44:55:66").is_of(&controller));
        assert!(!battery("/sys/power_supply/BAT0", "").is_of(&Controller::default()));
    }

    #[test]
    fn the_controllers_are_in_player_order_not_in_that_of_their_ids() {
        let mut controllers = Controllers::default();
        for (id, number) in [(1, 2), (2, 1)] {
            controllers.apply(ControllerEvent::Connected { id });
            controllers.apply(ControllerEvent::Player { id, number });
        }
        controllers.apply(ControllerEvent::Done);
        assert_eq!(controllers.ids(), [2, 1]);
    }

    #[test]
    fn the_active_controller_is_that_of_the_last_press_while_connected() {
        let mut controllers = Controllers::default();
        assert_eq!(controllers.active(), None);
        for (id, number) in [(1, 1), (2, 2)] {
            controllers.apply(ControllerEvent::Connected { id });
            controllers.apply(ControllerEvent::Player { id, number });
        }
        controllers.apply(ControllerEvent::Active { id: 2 });
        assert_eq!(controllers.active(), None, "not known yet");
        controllers.apply(ControllerEvent::Done);
        assert_eq!(controllers.active(), Some(2));
        controllers.apply(ControllerEvent::Removed { id: 1 });
        assert_eq!(controllers.active(), Some(2));
        controllers.apply(ControllerEvent::Removed { id: 2 });
        assert_eq!(controllers.active(), None);
    }
}
