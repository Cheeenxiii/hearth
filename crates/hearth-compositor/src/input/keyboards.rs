//! The keyboards the shell is told of: with no controller, one of them can
//! drive the interface (ADR 0023).

use crate::input::sources;
use crate::state::State;

/// The udev property of a device that has the keys to type with, and not
/// only a few, as a power button.
const KEYBOARD_PROPERTY: &str = "ID_INPUT_KEYBOARD";
/// Where the kernel puts the input devices that programs create.
const CREATED_BY_PROGRAMS: &str = "/sys/devices/virtual/input";

/// A connected keyboard.
#[derive(Debug)]
pub struct Keyboard {
    /// Counts the keyboards since the compositor started.
    pub id: u32,
    /// The name of its input device.
    device: String,
    /// The sysfs path of the device its kernel driver is bound to.
    pub syspath: String,
}

#[derive(Debug, Default)]
pub struct Keyboards {
    next_id: u32,
    connected: Vec<Keyboard>,
}

impl Keyboards {
    /// In connection order.
    pub fn connected(&self) -> &[Keyboard] {
        &self.connected
    }

    fn add(&mut self, device: &str, syspath: String) -> &Keyboard {
        let id = self.next_id;
        self.next_id += 1;
        self.connected.push(Keyboard {
            id,
            device: device.to_owned(),
            syspath,
        });
        &self.connected[self.connected.len() - 1]
    }

    fn remove(&mut self, device: &str) -> Option<Keyboard> {
        let index = self.connected.iter().position(|it| it.device == device)?;
        Some(self.connected.remove(index))
    }
}

/// The sysfs path of the device behind the input device `name`, if it is a
/// keyboard a player can type on.
pub fn driver_of_keyboard(name: &str) -> Option<String> {
    let device = sources::udev_device(name)?;
    let is_keyboard = device
        .property_value(KEYBOARD_PROPERTY)
        .is_some_and(|value| value == "1");
    let created = device.syspath().starts_with(CREATED_BY_PROGRAMS);
    (is_keyboard && !created).then(|| sources::driver_of(device))
}

impl State {
    /// Follows a keyboard that appeared: `device` names its input device.
    pub fn keyboard_added(&mut self, device: &str, syspath: String) {
        let keyboard = self.hearth.keyboards.add(device, syspath);
        tracing::info!(device, id = keyboard.id, "keyboard connected");
        if let Some(shell) = &self.hearth.shell {
            shell.keyboard(keyboard.id, keyboard.syspath.clone());
        }
    }

    /// Follows the removal of the input device `device`, if it is a keyboard.
    pub fn keyboard_removed(&mut self, device: &str) {
        let Some(keyboard) = self.hearth.keyboards.remove(device) else {
            return;
        };
        tracing::info!(device, id = keyboard.id, "keyboard disconnected");
        if let Some(shell) = &self.hearth.shell {
            shell.keyboard_removed(keyboard.id);
        }
    }
}
