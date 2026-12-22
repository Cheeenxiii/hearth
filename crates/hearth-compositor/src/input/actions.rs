//! Turns InputPlumber's intercepted events into presses and releases.
//!
//! InputPlumber reports each action as an `InputEvent(event, value)` signal
//! whose value is `1.0` for a press and `0.0` for a release: it applies its
//! own thresholds to sticks and triggers (`src/input/target/dbus.rs` in its
//! source). It also reports the release of every press it reported, a switch
//! to pass mode included (`src/input/composite_device/mod.rs`), but for two:
//!
//! - a button held while a device profile is loaded may never be released
//!   ([`Decoder::forget_movable_buttons`]), and InputPlumber then drops the next
//!   press of the button it was seen as. Releasing everything on that load would
//!   also release Guide, which is still held when its press leaves a game;
//! - L2 and R2: a controller may send such a press as a button before the
//!   trigger's first analog value, and the D-Bus target drops the button's
//!   release from that value on. The shell then misses the next press of that
//!   trigger.

use std::collections::{HashMap, HashSet};

use crate::input::{ShellInput, SystemKey, UiAction};

/// The event name of the Guide button, the only one InputPlumber intercepts
/// in pass mode, where its press switches the device to mode 2.
pub const GUIDE_EVENT: &str = "ui_guide";

/// What an InputPlumber event name stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Input {
    Action(UiAction),
    SystemKey(SystemKey),
}

impl Input {
    fn from_event(event: &str) -> Option<Input> {
        let action = match event {
            "ui_accept" => UiAction::Accept,
            "ui_back" => UiAction::Back,
            "ui_context" => UiAction::Context,
            "ui_action" => UiAction::Action,
            "ui_option" => UiAction::Option,
            "ui_select" => UiAction::Select,
            "ui_up" => UiAction::Up,
            "ui_down" => UiAction::Down,
            "ui_left" => UiAction::Left,
            "ui_right" => UiAction::Right,
            "ui_l1" => UiAction::L1,
            "ui_r1" => UiAction::R1,
            "ui_l2" => UiAction::L2,
            "ui_r2" => UiAction::R2,
            "ui_l3" => UiAction::L3,
            "ui_r3" => UiAction::R3,
            GUIDE_EVENT => UiAction::Guide,
            "ui_quick" => UiAction::Quick,
            "ui_volume_up" => return Some(Input::SystemKey(SystemKey::VolumeUp)),
            "ui_volume_down" => return Some(Input::SystemKey(SystemKey::VolumeDown)),
            "ui_volume_mute" => return Some(Input::SystemKey(SystemKey::Mute)),
            _ => return None,
        };
        Some(Input::Action(action))
    }

    fn event(self, pressed: bool, time_ms: u32) -> ShellInput {
        match self {
            Input::Action(action) => ShellInput::Action {
                action,
                pressed,
                time_ms,
            },
            Input::SystemKey(key) => ShellInput::SystemKey {
                key,
                pressed,
                time_ms,
            },
        }
    }
}

/// The pressed inputs of every InputPlumber device.
#[derive(Debug, Default)]
pub struct Decoder {
    devices: HashMap<String, HashSet<Input>>,
}

impl Decoder {
    /// Decodes one `InputEvent` of `device` into the press or release it
    /// causes, if any; events Hearth has no use for yield nothing.
    pub fn decode(
        &mut self,
        device: &str,
        event: &str,
        value: f64,
        time_ms: u32,
    ) -> Option<ShellInput> {
        let input = Input::from_event(event)?;
        let held = self.devices.entry(device.to_owned()).or_default();
        let pressed = value != 0.0;
        let changed = if pressed {
            held.insert(input)
        } else {
            held.remove(&input)
        };
        changed.then(|| input.event(pressed, time_ms))
    }

    /// Whether a device holds down Guide.
    pub fn holds_guide(&self) -> bool {
        self.devices
            .values()
            .any(|held| held.contains(&Input::Action(UiAction::Guide)))
    }

    /// Forgets every device for which `gone` holds, releasing what it held
    /// pressed, in no particular order.
    pub fn forget_where(&mut self, gone: impl Fn(&str) -> bool, time_ms: u32) -> Vec<ShellInput> {
        let mut released = Vec::new();
        self.devices.retain(|name, held| {
            if !gone(name) {
                return true;
            }
            released.extend(held.drain().map(|input| input.event(false, time_ms)));
            false
        });
        released
    }

    /// Forgets every device, releasing what they held pressed, in no
    /// particular order.
    pub fn forget_all(&mut self, time_ms: u32) -> Vec<ShellInput> {
        self.forget_where(|_| true, time_ms)
    }

    /// Forgets the buttons that games may see as another of the devices for
    /// which `returned` holds, releasing what was held pressed, in no
    /// particular order: the buttons are themselves again, and the release of
    /// one that was pressed as another may name either.
    pub fn forget_movable_buttons(
        &mut self,
        returned: impl Fn(&str) -> bool,
        time_ms: u32,
    ) -> Vec<ShellInput> {
        let mut released = Vec::new();
        for (_, held) in self.devices.iter_mut().filter(|(name, _)| returned(name)) {
            held.retain(|&input| {
                let movable = matches!(input, Input::Action(action) if action.is_movable_button());
                if movable {
                    released.push(input.event(false, time_ms));
                }
                !movable
            });
        }
        released
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(action: UiAction, pressed: bool) -> ShellInput {
        ShellInput::Action {
            action,
            pressed,
            time_ms: 7,
        }
    }

    #[test]
    fn buttons_press_and_release() {
        let mut decoder = Decoder::default();
        assert_eq!(
            decoder.decode("pad", "ui_accept", 1.0, 7),
            Some(action(UiAction::Accept, true))
        );
        assert_eq!(decoder.decode("pad", "ui_accept", 1.0, 7), None);
        assert_eq!(
            decoder.decode("pad", "ui_accept", 0.0, 7),
            Some(action(UiAction::Accept, false))
        );
        assert_eq!(decoder.decode("pad", "ui_accept", 0.0, 7), None);
    }

    #[test]
    fn every_protocol_action_has_an_event_name() {
        let names = [
            ("ui_accept", UiAction::Accept),
            ("ui_back", UiAction::Back),
            ("ui_context", UiAction::Context),
            ("ui_action", UiAction::Action),
            ("ui_option", UiAction::Option),
            ("ui_select", UiAction::Select),
            ("ui_up", UiAction::Up),
            ("ui_down", UiAction::Down),
            ("ui_left", UiAction::Left),
            ("ui_right", UiAction::Right),
            ("ui_l1", UiAction::L1),
            ("ui_r1", UiAction::R1),
            ("ui_l2", UiAction::L2),
            ("ui_r2", UiAction::R2),
            ("ui_l3", UiAction::L3),
            ("ui_r3", UiAction::R3),
            ("ui_guide", UiAction::Guide),
            ("ui_quick", UiAction::Quick),
        ];
        for (name, expected) in names {
            let mut decoder = Decoder::default();
            assert_eq!(
                decoder.decode("pad", name, 1.0, 7),
                Some(action(expected, true)),
                "{name}"
            );
        }
    }

    #[test]
    fn volume_and_mute_events_are_system_keys() {
        let mut decoder = Decoder::default();
        assert_eq!(
            decoder.decode("pad", "ui_volume_up", 1.0, 7),
            Some(ShellInput::SystemKey {
                key: SystemKey::VolumeUp,
                pressed: true,
                time_ms: 7
            })
        );
        assert_eq!(
            decoder.decode("pad", "ui_volume_down", 1.0, 7),
            Some(ShellInput::SystemKey {
                key: SystemKey::VolumeDown,
                pressed: true,
                time_ms: 7
            })
        );
        assert_eq!(
            decoder.decode("pad", "ui_volume_mute", 1.0, 7),
            Some(ShellInput::SystemKey {
                key: SystemKey::Mute,
                pressed: true,
                time_ms: 7
            })
        );
    }

    #[test]
    fn unused_events_are_dropped() {
        let mut decoder = Decoder::default();
        for name in ["ui_quick2", "ui_osk", "ui_touch", "none", "custom"] {
            assert_eq!(decoder.decode("pad", name, 1.0, 7), None, "{name}");
        }
    }

    #[test]
    fn guide_is_held_until_its_release_or_its_device_goes() {
        let mut decoder = Decoder::default();
        decoder.decode("other", "ui_accept", 1.0, 7);
        assert!(!decoder.holds_guide());
        decoder.decode("pad", GUIDE_EVENT, 1.0, 7);
        assert!(decoder.holds_guide());
        decoder.decode("pad", GUIDE_EVENT, 0.0, 7);
        assert!(!decoder.holds_guide());

        decoder.decode("pad", GUIDE_EVENT, 1.0, 7);
        decoder.forget_where(|device| device == "pad", 7);
        assert!(!decoder.holds_guide());
    }

    #[test]
    fn devices_are_independent() {
        let mut decoder = Decoder::default();
        assert_eq!(
            decoder.decode("one", "ui_accept", 1.0, 7),
            Some(action(UiAction::Accept, true))
        );
        assert_eq!(
            decoder.decode("two", "ui_accept", 1.0, 7),
            Some(action(UiAction::Accept, true))
        );
        assert_eq!(
            decoder.decode("one", "ui_accept", 0.0, 7),
            Some(action(UiAction::Accept, false))
        );
        assert_eq!(
            decoder.decode("two", "ui_accept", 0.0, 7),
            Some(action(UiAction::Accept, false))
        );
    }

    #[test]
    fn forgetting_devices_releases_what_they_held() {
        let mut decoder = Decoder::default();
        decoder.decode("pad", "ui_guide", 1.0, 7);
        decoder.decode("pad", "ui_volume_up", 1.0, 7);
        decoder.decode("other", "ui_accept", 1.0, 7);
        let released = decoder.forget_where(|device| device == "pad", 7);
        assert_eq!(released.len(), 2);
        assert!(released.contains(&action(UiAction::Guide, false)));
        assert!(released.contains(&ShellInput::SystemKey {
            key: SystemKey::VolumeUp,
            pressed: false,
            time_ms: 7
        }));
        assert_eq!(decoder.forget_where(|device| device == "pad", 7), []);
        assert_eq!(
            decoder.decode("other", "ui_accept", 0.0, 7),
            Some(action(UiAction::Accept, false))
        );
    }

    #[test]
    fn forgetting_every_device_releases_what_they_held() {
        let mut decoder = Decoder::default();
        decoder.decode("pad", "ui_guide", 1.0, 7);
        decoder.decode("other", "ui_accept", 1.0, 7);
        let released = decoder.forget_all(7);
        assert_eq!(released.len(), 2);
        assert!(released.contains(&action(UiAction::Guide, false)));
        assert!(released.contains(&action(UiAction::Accept, false)));
        assert_eq!(decoder.forget_all(7), []);
        assert_eq!(decoder.decode("other", "ui_accept", 0.0, 7), None);
    }

    #[test]
    fn buttons_that_are_themselves_again_are_released() {
        let mut decoder = Decoder::default();
        for event in ["ui_accept", "ui_guide", "ui_right"] {
            decoder.decode("pad", event, 1.0, 7);
        }
        decoder.decode("other", "ui_accept", 1.0, 7);
        assert_eq!(
            decoder.forget_movable_buttons(|device| device == "pad", 7),
            [action(UiAction::Accept, false)]
        );
        assert_eq!(decoder.decode("pad", "ui_accept", 0.0, 7), None);
        assert_eq!(
            decoder.decode("pad", "ui_guide", 0.0, 7),
            Some(action(UiAction::Guide, false))
        );
        assert_eq!(
            decoder.decode("pad", "ui_right", 0.0, 7),
            Some(action(UiAction::Right, false))
        );
    }
}
