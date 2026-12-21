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

/// The event name of the Guide button, which InputPlumber reports in every
/// intercept mode.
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
    pressed: HashMap<String, HashSet<Input>>,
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
        let pressed = self.pressed.entry(device.to_owned()).or_default();
        let mut events = Vec::new();
        if value > 0.0
            && let Some(opposite) = input.opposite()
            && pressed.remove(&opposite)
        {
            events.push(opposite.event(false, time_ms));
        }
        let is_pressed = pressed.contains(&input);
        if !is_pressed && value >= PRESS_THRESHOLD {
            pressed.insert(input);
            events.push(input.event(true, time_ms));
        } else if is_pressed && value < RELEASE_THRESHOLD {
            pressed.remove(&input);
            events.push(input.event(false, time_ms));
        }
        events
    }

    /// Forgets every device for which `gone` holds, releasing what it held
    /// pressed, in no particular order.
    pub fn forget_where(&mut self, gone: impl Fn(&str) -> bool, time_ms: u32) -> Vec<ShellInput> {
        let mut released = Vec::new();
        self.pressed.retain(|device, inputs| {
            if !gone(device) {
                return true;
            }
            released.extend(inputs.drain().map(|input| input.event(false, time_ms)));
            false
        });
        released
    }

    /// Forgets every device, releasing what they held pressed, in no
    /// particular order.
    pub fn forget_all(&mut self, time_ms: u32) -> Vec<ShellInput> {
        self.forget_where(|_| true, time_ms)
    }

    /// Forgets every input but Guide, releasing what was held pressed, in
    /// no particular order: in pass mode, InputPlumber reports Guide only,
    /// so the next value of any other input is decoded as if it were the
    /// first.
    pub fn forget_all_but_guide(&mut self, time_ms: u32) -> Vec<ShellInput> {
        let guide = Input::Action(UiAction::Guide);
        let mut released = Vec::new();
        for inputs in self.pressed.values_mut() {
            inputs.retain(|&input| {
                if input == guide {
                    return true;
                }
                released.push(input.event(false, time_ms));
                false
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
    fn volume_events_are_system_keys() {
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
    }

    #[test]
    fn unused_events_are_dropped() {
        let mut decoder = Decoder::default();
        for name in [
            "ui_l3",
            "ui_r3",
            "ui_quick2",
            "ui_volume_mute",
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
    fn forgetting_all_but_guide_releases_the_rest() {
        let mut decoder = Decoder::default();
        decoder.decode("pad", "ui_guide", 1.0, 7);
        decoder.decode("pad", "ui_volume_down", 1.0, 7);
        decoder.decode("other", "ui_accept", 1.0, 7);
        let released = decoder.forget_all_but_guide(7);
        assert_eq!(released.len(), 2);
        assert!(released.contains(&action(UiAction::Accept, false)));
        assert!(released.contains(&ShellInput::SystemKey {
            key: SystemKey::VolumeDown,
            pressed: false,
            time_ms: 7
        }));
        assert_eq!(decoder.forget_all_but_guide(7), []);
        assert_eq!(decoder.decode("other", "ui_accept", 0.0, 7), []);
        assert_eq!(
            decoder.decode("pad", "ui_guide", 0.0, 7),
            [action(UiAction::Guide, false)]
        );
    }

    #[test]
    fn a_stick_forgotten_while_held_presses_again_from_its_next_value() {
        let mut decoder = Decoder::default();
        decoder.decode("pad", "ui_right", 0.9, 7);
        assert_eq!(
            decoder.forget_all_but_guide(7),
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
}
