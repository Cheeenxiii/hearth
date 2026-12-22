//! Turns InputPlumber's intercepted events into presses and releases.
//!
//! InputPlumber reports each action as an `InputEvent(event, value)` signal
//! whose value is `1.0`/`0.0` for buttons and analog for sticks and triggers
//! (`src/input/event/dbus.rs` in its source). A stick axis is split into two
//! directions, and a direction is only reported while the axis points its
//! way: moving a stick from right straight to left reports `ui_left` values
//! but may never report `ui_right` at zero. A value on one direction
//! therefore also releases the opposite one.

use std::collections::{HashMap, HashSet};

use crate::input::{ShellInput, SystemKey, UiAction};

/// An analog value at or above this presses its action.
const PRESS_THRESHOLD: f64 = 0.5;
/// A pressed action whose value falls below this is released.
const RELEASE_THRESHOLD: f64 = 0.3;

/// The event names of the buttons InputPlumber reports in every intercept
/// mode: Guide, and the quick button through the image's intercept
/// activation (ADR 0012). In pass mode, either may switch its device to
/// mode 2.
pub const GUIDE_EVENT: &str = "ui_guide";
pub const QUICK_EVENT: &str = "ui_quick";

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
            QUICK_EVENT => UiAction::Quick,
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
    /// reported no value since. InputPlumber gives the release of the button
    /// itself to the game. It reports one of its own when the mode changes
    /// (version 0.86.1, from its source); should that one miss, their next
    /// press is decoded as a release followed by a press.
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
        if value > 0.0
            && let Some(opposite) = input.opposite()
            && device.pressed.remove(&opposite)
        {
            events.push(opposite.event(false, time_ms));
        }
        let is_pressed = device.pressed.contains(&input);
        if value >= PRESS_THRESHOLD && (!is_pressed || held_into_pass_mode) {
            if is_pressed {
                events.push(input.event(false, time_ms));
            }
            device.pressed.insert(input);
            events.push(input.event(true, time_ms));
        } else if is_pressed && value < RELEASE_THRESHOLD {
            device.pressed.remove(&input);
            events.push(input.event(false, time_ms));
        }
        events
    }

    /// Whether a device holds down Guide or Quick, pressed since it entered
    /// pass mode: its release is still to come.
    pub fn holds_pass_mode_input(&self) -> bool {
        self.devices.values().any(|device| {
            device.pressed.iter().any(|input| {
                matches!(input, Input::Action(action) if action.reaches_shell_in_every_state())
                    && !device.held_into_pass_mode.contains(input)
            })
        })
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
        for (_, device) in self.devices.iter_mut().filter(|(name, _)| returned(name)) {
            device.pressed.retain(|&input| {
                let movable = matches!(input, Input::Action(action) if action.is_movable_button());
                if movable {
                    released.push(input.event(false, time_ms));
                }
                !movable
            });
        }
        released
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
    fn analog_values_use_hysteresis() {
        let mut decoder = Decoder::default();
        assert_eq!(decoder.decode("pad", "ui_r2", 0.49, 7), []);
        assert_eq!(
            decoder.decode("pad", "ui_r2", 0.5, 7),
            [action(UiAction::R2, true)]
        );
        assert_eq!(decoder.decode("pad", "ui_r2", 0.3, 7), []);
        assert_eq!(decoder.decode("pad", "ui_r2", 0.45, 7), []);
        assert_eq!(
            decoder.decode("pad", "ui_r2", 0.29, 7),
            [action(UiAction::R2, false)]
        );
        assert_eq!(decoder.decode("pad", "ui_r2", 0.4, 7), []);
    }

    #[test]
    fn a_stick_crossing_the_centre_releases_the_opposite_direction() {
        let mut decoder = Decoder::default();
        assert_eq!(
            decoder.decode("pad", "ui_right", 0.9, 7),
            [action(UiAction::Right, true)]
        );
        assert_eq!(
            decoder.decode("pad", "ui_left", 0.1, 7),
            [action(UiAction::Right, false)]
        );
        assert_eq!(
            decoder.decode("pad", "ui_left", 0.9, 7),
            [action(UiAction::Left, true)]
        );

        assert_eq!(
            decoder.decode("pad", "ui_up", 1.0, 7),
            [action(UiAction::Up, true)]
        );
        assert_eq!(
            decoder.decode("pad", "ui_down", 1.0, 7),
            [action(UiAction::Up, false), action(UiAction::Down, true)]
        );
    }

    #[test]
    fn a_centred_axis_does_not_release_the_opposite_direction() {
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
    fn guide_and_quick_are_held_in_pass_mode_until_their_release() {
        for name in [GUIDE_EVENT, QUICK_EVENT] {
            let mut decoder = Decoder::default();
            decoder.decode("other", "ui_accept", 1.0, 7);
            assert!(!decoder.holds_pass_mode_input());
            decoder.decode("pad", name, 1.0, 7);
            assert!(decoder.holds_pass_mode_input(), "{name}");
            decoder.decode("pad", name, 0.0, 7);
            assert!(!decoder.holds_pass_mode_input(), "{name}");

            decoder.decode("pad", name, 1.0, 7);
            decoder.forget_where(|device| device == "pad", 7);
            assert!(!decoder.holds_pass_mode_input(), "{name}: device gone");
        }
    }

    #[test]
    fn a_guide_held_into_pass_mode_has_no_release_to_come() {
        let mut decoder = Decoder::default();
        decoder.decode("pad", "ui_guide", 1.0, 7);
        decoder.forget_all_but_pass_mode_inputs(|_| true, 7);
        assert!(!decoder.holds_pass_mode_input());
        decoder.decode("pad", "ui_guide", 1.0, 7);
        assert!(decoder.holds_pass_mode_input(), "pressed again");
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
    fn a_stick_forgotten_while_held_presses_again_from_its_next_value() {
        let mut decoder = Decoder::default();
        decoder.decode("pad", "ui_right", 0.9, 7);
        assert_eq!(
            decoder.forget_all_but_pass_mode_inputs(|_| true, 7),
            [action(UiAction::Right, false)]
        );
        assert_eq!(decoder.decode("pad", "ui_right", 0.4, 7), []);
        assert_eq!(decoder.decode("pad", "ui_left", 0.2, 7), []);
        assert_eq!(
            decoder.decode("pad", "ui_left", 0.6, 7),
            [action(UiAction::Left, true)]
        );
        assert_eq!(
            decoder.decode("pad", "ui_right", 0.8, 7),
            [action(UiAction::Left, false), action(UiAction::Right, true)]
        );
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
        assert_eq!(decoder.decode("pad", "ui_accept", 0.0, 7), []);
        assert_eq!(
            decoder.decode("pad", "ui_guide", 0.0, 7),
            [action(UiAction::Guide, false)]
        );
        assert_eq!(
            decoder.decode("pad", "ui_right", 0.0, 7),
            [action(UiAction::Right, false)]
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
