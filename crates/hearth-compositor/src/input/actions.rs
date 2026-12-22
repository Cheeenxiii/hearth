//! Turns InputPlumber's intercepted events into presses and releases.
//!
//! InputPlumber reports each action as an `InputEvent(event, value)` signal
//! whose value is `1.0` for a press and `0.0` for a release: it applies its
//! own thresholds to sticks and triggers (`src/input/target/dbus.rs` in its
//! source). A D-pad that the kernel reports as a hat axis may go from one
//! direction straight to the opposite one; InputPlumber then reports the
//! press of the new direction and never the release of the old one
//! (`src/input/event/native.rs`). The press of a direction therefore also
//! releases the opposite one.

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
            GUIDE_EVENT => UiAction::Guide,
            "ui_quick" => UiAction::Quick,
            "ui_volume_up" => return Some(Input::SystemKey(SystemKey::VolumeUp)),
            "ui_volume_down" => return Some(Input::SystemKey(SystemKey::VolumeDown)),
            "ui_volume_mute" => return Some(Input::SystemKey(SystemKey::Mute)),
            _ => return None,
        };
        Some(Input::Action(action))
    }

    /// The other direction of the same stick or D-pad axis.
    fn opposite(self) -> Option<Input> {
        let opposite = match self {
            Input::Action(UiAction::Up) => UiAction::Down,
            Input::Action(UiAction::Down) => UiAction::Up,
            Input::Action(UiAction::Left) => UiAction::Right,
            Input::Action(UiAction::Right) => UiAction::Left,
            _ => return None,
        };
        Some(Input::Action(opposite))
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

/// Press state of every action, per InputPlumber device.
#[derive(Debug, Default)]
pub struct Decoder {
    devices: HashMap<String, DeviceState>,
}

/// Press state of one InputPlumber device.
#[derive(Debug, Default)]
struct DeviceState {
    pressed: HashSet<Input>,
    /// Pressed inputs that were held when pass mode was entered and have
    /// reported no value since. InputPlumber may give their release to the
    /// game rather than report it (unverified), so their next press is
    /// decoded as a release followed by a press.
    held_into_pass_mode: HashSet<Input>,
}

impl Decoder {
    /// Decodes one `InputEvent` of `device`. Returns the presses and
    /// releases it causes, releases first; events Hearth has no use for
    /// yield nothing.
    pub fn decode(
        &mut self,
        device: &str,
        event: &str,
        value: f64,
        time_ms: u32,
    ) -> Vec<ShellInput> {
        let Some(input) = Input::from_event(event) else {
            return Vec::new();
        };
        let device = self.devices.entry(device.to_owned()).or_default();
        let held_into_pass_mode = device.held_into_pass_mode.remove(&input);
        let mut events = Vec::new();
        let is_press = value != 0.0;
        if is_press
            && let Some(opposite) = input.opposite()
            && device.pressed.remove(&opposite)
        {
            events.push(opposite.event(false, time_ms));
        }
        let is_pressed = device.pressed.contains(&input);
        if is_press && (!is_pressed || held_into_pass_mode) {
            if is_pressed {
                events.push(input.event(false, time_ms));
            }
            device.pressed.insert(input);
            events.push(input.event(true, time_ms));
        } else if is_pressed && !is_press {
            device.pressed.remove(&input);
            events.push(input.event(false, time_ms));
        }
        events
    }

    /// Forgets every device for which `gone` holds, releasing what it held
    /// pressed, in no particular order.
    pub fn forget_where(&mut self, gone: impl Fn(&str) -> bool, time_ms: u32) -> Vec<ShellInput> {
        let mut released = Vec::new();
        self.devices.retain(|name, device| {
            if !gone(name) {
                return true;
            }
            released.extend(
                device
                    .pressed
                    .drain()
                    .map(|input| input.event(false, time_ms)),
            );
            false
        });
        released
    }

    /// Forgets every device, releasing what they held pressed, in no
    /// particular order.
    pub fn forget_all(&mut self, time_ms: u32) -> Vec<ShellInput> {
        self.forget_where(|_| true, time_ms)
    }

    /// Forgets every input but Guide and Quick of the devices for which
    /// `in_pass_mode` holds, releasing what was held pressed, in no
    /// particular order: in pass mode, InputPlumber reports the presses of
    /// those two only, so the next value of any other input is decoded as if
    /// it were the first. Guide and Quick stay pressed until their next
    /// value.
    pub fn forget_all_but_pass_mode_inputs(
        &mut self,
        in_pass_mode: impl Fn(&str) -> bool,
        time_ms: u32,
    ) -> Vec<ShellInput> {
        let mut released = Vec::new();
        for (name, device) in &mut self.devices {
            if !in_pass_mode(name) {
                continue;
            }
            device.pressed.retain(|&input| {
                if let Input::Action(action) = input
                    && action.reaches_shell_in_every_state()
                {
                    return true;
                }
                released.push(input.event(false, time_ms));
                false
            });
            device.held_into_pass_mode.clone_from(&device.pressed);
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
            [action(UiAction::Accept, true)]
        );
        assert_eq!(decoder.decode("pad", "ui_accept", 1.0, 7), []);
        assert_eq!(
            decoder.decode("pad", "ui_accept", 0.0, 7),
            [action(UiAction::Accept, false)]
        );
        assert_eq!(decoder.decode("pad", "ui_accept", 0.0, 7), []);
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
            ("ui_guide", UiAction::Guide),
            ("ui_quick", UiAction::Quick),
        ];
        for (name, expected) in names {
            let mut decoder = Decoder::default();
            assert_eq!(
                decoder.decode("pad", name, 1.0, 7),
                [action(expected, true)],
                "{name}"
            );
        }
    }

    #[test]
    fn volume_and_mute_events_are_system_keys() {
        let mut decoder = Decoder::default();
        assert_eq!(
            decoder.decode("pad", "ui_volume_up", 1.0, 7),
            [ShellInput::SystemKey {
                key: SystemKey::VolumeUp,
                pressed: true,
                time_ms: 7
            }]
        );
        assert_eq!(
            decoder.decode("pad", "ui_volume_down", 1.0, 7),
            [ShellInput::SystemKey {
                key: SystemKey::VolumeDown,
                pressed: true,
                time_ms: 7
            }]
        );
        assert_eq!(
            decoder.decode("pad", "ui_volume_mute", 1.0, 7),
            [ShellInput::SystemKey {
                key: SystemKey::Mute,
                pressed: true,
                time_ms: 7
            }]
        );
    }

    #[test]
    fn unused_events_are_dropped() {
        let mut decoder = Decoder::default();
        for name in [
            "ui_l3",
            "ui_r3",
            "ui_quick2",
            "ui_osk",
            "ui_touch",
            "none",
            "custom",
        ] {
            assert_eq!(decoder.decode("pad", name, 1.0, 7), [], "{name}");
        }
    }

    #[test]
    fn a_direction_releases_the_opposite_one() {
        for (from, to, released, pressed) in [
            ("ui_right", "ui_left", UiAction::Right, UiAction::Left),
            ("ui_left", "ui_right", UiAction::Left, UiAction::Right),
            ("ui_up", "ui_down", UiAction::Up, UiAction::Down),
            ("ui_down", "ui_up", UiAction::Down, UiAction::Up),
        ] {
            let mut decoder = Decoder::default();
            decoder.decode("pad", from, 1.0, 7);
            assert_eq!(
                decoder.decode("pad", to, 1.0, 7),
                [action(released, false), action(pressed, true)],
                "{from} to {to}"
            );
            assert_eq!(
                decoder.decode("pad", to, 0.0, 7),
                [action(pressed, false)],
                "{to} released"
            );
        }
    }

    #[test]
    fn a_released_direction_leaves_the_opposite_one() {
        let mut decoder = Decoder::default();
        decoder.decode("pad", "ui_right", 1.0, 7);
        assert_eq!(decoder.decode("pad", "ui_left", 0.0, 7), []);
        assert_eq!(
            decoder.decode("pad", "ui_right", 0.0, 7),
            [action(UiAction::Right, false)]
        );
    }

    #[test]
    fn devices_are_independent() {
        let mut decoder = Decoder::default();
        assert_eq!(
            decoder.decode("one", "ui_accept", 1.0, 7),
            [action(UiAction::Accept, true)]
        );
        assert_eq!(
            decoder.decode("two", "ui_accept", 1.0, 7),
            [action(UiAction::Accept, true)]
        );
        assert_eq!(
            decoder.decode("one", "ui_accept", 0.0, 7),
            [action(UiAction::Accept, false)]
        );
        assert_eq!(
            decoder.decode("two", "ui_accept", 0.0, 7),
            [action(UiAction::Accept, false)]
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
            [action(UiAction::Accept, false)]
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
        assert_eq!(decoder.decode("other", "ui_accept", 0.0, 7), []);
    }

    #[test]
    fn forgetting_all_but_guide_and_quick_releases_the_rest() {
        let mut decoder = Decoder::default();
        decoder.decode("pad", "ui_guide", 1.0, 7);
        decoder.decode("pad", "ui_quick", 1.0, 7);
        decoder.decode("pad", "ui_volume_down", 1.0, 7);
        decoder.decode("other", "ui_accept", 1.0, 7);
        let released = decoder.forget_all_but_pass_mode_inputs(|_| true, 7);
        assert_eq!(released.len(), 2);
        assert!(released.contains(&action(UiAction::Accept, false)));
        assert!(released.contains(&ShellInput::SystemKey {
            key: SystemKey::VolumeDown,
            pressed: false,
            time_ms: 7
        }));
        assert_eq!(decoder.forget_all_but_pass_mode_inputs(|_| true, 7), []);
        assert_eq!(decoder.decode("other", "ui_accept", 0.0, 7), []);
        assert_eq!(
            decoder.decode("pad", "ui_guide", 0.0, 7),
            [action(UiAction::Guide, false)]
        );
        assert_eq!(
            decoder.decode("pad", "ui_quick", 0.0, 7),
            [action(UiAction::Quick, false)]
        );
    }

    #[test]
    fn guide_and_quick_held_into_pass_mode_press_again() {
        let mut decoder = Decoder::default();
        decoder.decode("pad", "ui_guide", 1.0, 7);
        decoder.decode("pad", "ui_quick", 1.0, 7);
        assert_eq!(decoder.forget_all_but_pass_mode_inputs(|_| true, 7), []);
        assert_eq!(
            decoder.decode("pad", "ui_quick", 1.0, 7),
            [
                action(UiAction::Quick, false),
                action(UiAction::Quick, true)
            ]
        );
        assert_eq!(decoder.decode("pad", "ui_quick", 1.0, 7), []);
        assert_eq!(
            decoder.decode("pad", "ui_quick", 0.0, 7),
            [action(UiAction::Quick, false)]
        );
        assert_eq!(
            decoder.decode("pad", "ui_guide", 1.0, 7),
            [
                action(UiAction::Guide, false),
                action(UiAction::Guide, true)
            ]
        );
    }

    #[test]
    fn a_release_reported_in_pass_mode_ends_the_hold() {
        let mut decoder = Decoder::default();
        decoder.decode("pad", "ui_quick", 1.0, 7);
        decoder.forget_all_but_pass_mode_inputs(|_| true, 7);
        assert_eq!(
            decoder.decode("pad", "ui_quick", 0.0, 7),
            [action(UiAction::Quick, false)]
        );
        assert_eq!(
            decoder.decode("pad", "ui_quick", 1.0, 7),
            [action(UiAction::Quick, true)]
        );
        assert_eq!(decoder.decode("pad", "ui_quick", 1.0, 7), []);
    }

    #[test]
    fn a_direction_forgotten_while_held_presses_again() {
        let mut decoder = Decoder::default();
        decoder.decode("pad", "ui_right", 1.0, 7);
        assert_eq!(
            decoder.forget_all_but_pass_mode_inputs(|_| true, 7),
            [action(UiAction::Right, false)]
        );
        assert_eq!(decoder.decode("pad", "ui_right", 0.0, 7), []);
        assert_eq!(
            decoder.decode("pad", "ui_right", 1.0, 7),
            [action(UiAction::Right, true)]
        );
    }

    #[test]
    fn only_the_devices_in_pass_mode_forget_their_inputs() {
        let mut decoder = Decoder::default();
        decoder.decode("tested", "ui_accept", 1.0, 7);
        decoder.decode("other", "ui_accept", 1.0, 7);
        assert_eq!(
            decoder.forget_all_but_pass_mode_inputs(|device| device == "tested", 7),
            [action(UiAction::Accept, false)]
        );
        assert_eq!(
            decoder.decode("other", "ui_accept", 0.0, 7),
            [action(UiAction::Accept, false)]
        );
    }
}
