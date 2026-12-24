//! The keyboards the shell is told of: with no controller, one of them can
//! drive the interface (ADR 0023). Those built into a machine that folds them
//! back behind its screen turn off meanwhile, when the shell asks (ADR 0058).

use smithay::backend::input::KeyState;
use smithay::input::keyboard::Keycode;

use crate::input::monotonic_ms;
use crate::input::sources;
use crate::protocols::hearth_shell::hearth_shell_v1::{self, HearthShellV1};
use crate::state::{Hearth, State};

/// What udev tells of an input device with keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyDeviceFacts {
    /// The sysfs path of the device its kernel driver is bound to.
    pub syspath: String,
    /// That of the whole device behind it: over USB, one keyboard can have
    /// several drivers.
    pub hardware: String,
    pub kind: KeyDeviceKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyDeviceKind {
    /// It has the keys to type with. `built_in`: no connector leads to it.
    Keyboard { built_in: bool },
    /// Such as the media keys of a keyboard, which may come as a device of
    /// their own.
    Other,
}

/// An input device with keys.
#[derive(Debug)]
struct KeyDevice {
    /// The name of its input device.
    name: String,
    /// Counts the devices with keys since the compositor started.
    id: u32,
    facts: KeyDeviceFacts,
    /// The keys down that were not dropped.
    held: Vec<Keycode>,
}

/// A device that tells whether the machine is folded.
#[derive(Debug)]
struct Hinge {
    name: String,
    folded: bool,
}

#[derive(Debug, Default)]
pub struct Keyboards {
    next_id: u32,
    devices: Vec<KeyDevice>,
    hinges: Vec<Hinge>,
    /// Whether the shell turned the built-in keyboards off.
    built_in_off: bool,
    /// The ids of the keyboards the shell knows.
    told: Vec<u32>,
    told_folded: Option<bool>,
}

impl Keyboards {
    /// Follows a key of the input device `name`; false for one to drop: a key
    /// of a keyboard that is off, or the release of one dropped before.
    pub fn takes(&mut self, name: &str, key: Keycode, state: KeyState) -> bool {
        let Some(index) = self.devices.iter().position(|it| it.name == name) else {
            return true;
        };
        if state == KeyState::Pressed && self.is_off(&self.devices[index]) {
            return false;
        }
        let held = &mut self.devices[index].held;
        let was_held = held.contains(&key);
        held.retain(|&it| it != key);
        if state == KeyState::Pressed {
            held.push(key);
            return true;
        }
        was_held
    }

    /// Whether `device` is a built-in keyboard that is off, or a part of one.
    fn is_off(&self, device: &KeyDevice) -> bool {
        self.built_in_off
            && self.devices.iter().any(|keyboard| {
                keyboard.facts.kind == KeyDeviceKind::Keyboard { built_in: true }
                    && keyboard.facts.hardware == device.facts.hardware
            })
    }

    /// Whether the machine is folded; none when it does not tell.
    fn folded(&self) -> Option<bool> {
        (!self.hinges.is_empty()).then(|| self.hinges.iter().any(|hinge| hinge.folded))
    }

    /// Tells a shell that just came everything.
    pub fn tell_all(&mut self, shell: &HearthShellV1) {
        self.told.clear();
        self.tell_keyboards(shell);
        self.tell_posture(shell);
    }

    fn tell_keyboards(&mut self, shell: &HearthShellV1) {
        let devices = &self.devices;
        self.told.retain(|&id| {
            let stays = devices.iter().any(|device| device.id == id);
            if !stays {
                shell.keyboard_removed(id);
            }
            stays
        });
        for device in devices {
            if let KeyDeviceKind::Keyboard { built_in } = device.facts.kind
                && !self.told.contains(&device.id)
            {
                self.told.push(device.id);
                shell.keyboard(device.id, device.facts.syspath.clone(), built_in.into());
            }
        }
    }

    fn tell_posture(&mut self, shell: &HearthShellV1) {
        self.told_folded = self.folded();
        shell.posture(match self.told_folded {
            None => hearth_shell_v1::Posture::Unknown,
            Some(false) => hearth_shell_v1::Posture::Open,
            Some(true) => hearth_shell_v1::Posture::Folded,
        });
    }
}

/// The facts about the input device `name`, which has keys.
pub fn key_device_facts(name: &str) -> Option<KeyDeviceFacts> {
    sources::udev_device(name).map(sources::key_device_facts)
}

impl Hearth {
    /// Tells the shell what changed of the keyboards and of the posture since
    /// the last dispatch: devices that go and come back at once, as after a
    /// session pause, change no posture.
    pub fn follow_keyboards(&mut self) {
        let Some(shell) = &self.shell else {
            return;
        };
        self.keyboards.tell_keyboards(shell);
        if self.keyboards.folded() != self.keyboards.told_folded {
            self.keyboards.tell_posture(shell);
        }
    }

    /// Follows an input device with keys that appeared.
    pub fn key_device_added(&mut self, name: &str, facts: KeyDeviceFacts) {
        tracing::info!(name, ?facts, "device with keys connected");
        let id = self.keyboards.next_id;
        self.keyboards.next_id += 1;
        self.keyboards.devices.push(KeyDevice {
            name: name.to_owned(),
            id,
            facts,
            held: Vec::new(),
        });
    }

    /// Follows the removal of the input device `name`.
    pub fn key_device_removed(&mut self, name: &str) {
        let connected = self.keyboards.devices.len();
        self.keyboards.devices.retain(|device| device.name != name);
        if self.keyboards.devices.len() < connected {
            tracing::info!(name, "device with keys disconnected");
        }
    }

    /// Follows an input device that tells whether the machine is folded: not
    /// until it says so.
    pub fn hinge_added(&mut self, name: &str) {
        tracing::info!(name, "the machine tells whether it is folded");
        self.keyboards.hinges.push(Hinge {
            name: name.to_owned(),
            folded: false,
        });
    }

    pub fn hinge_removed(&mut self, name: &str) {
        self.keyboards.hinges.retain(|hinge| hinge.name != name);
    }

    pub fn hinge_moved(&mut self, name: &str, folded: bool) {
        tracing::info!(name, folded, "the machine is folded or opened");
        let hinges = self.keyboards.hinges.iter_mut();
        for hinge in hinges.filter(|hinge| hinge.name == name) {
            hinge.folded = folded;
        }
    }
}

impl State {
    /// Turns the built-in keyboards off, which releases their keys, or on.
    pub fn turn_off_built_in_keyboards(&mut self, off: bool) {
        let keyboards = &mut self.hearth.keyboards;
        if std::mem::replace(&mut keyboards.built_in_off, off) == off {
            return;
        }
        tracing::info!(off, "built-in keyboards turned off or on");
        let mut released = Vec::new();
        for index in 0..keyboards.devices.len() {
            if keyboards.is_off(&keyboards.devices[index]) {
                released.append(&mut keyboards.devices[index].held);
            }
        }
        for key in released {
            self.type_key(key, KeyState::Released, monotonic_ms());
        }
    }
}
