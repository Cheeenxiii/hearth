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
//!
//! The volume keys of a device never come this way: they are keyboard events,
//! which InputPlumber writes to its virtual keyboard in every mode used here.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use crate::input::{ConfirmPlace, ShellInput, UiAction};

/// The event name of the Guide button, the only one InputPlumber intercepts
/// in pass mode, where its press switches the device to gamepad only by itself.
pub const GUIDE_EVENT: &str = "ui_guide";

/// The action an InputPlumber event name stands for, where the bottom button
/// confirms.
fn action_of(event: &str) -> Option<UiAction> {
    Some(match event {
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
        "ui_screenshot" => UiAction::Capture,
        _ => return None,
    })
}

/// What a press of the button of `action` does on a controller whose button at
/// `confirm` confirms.
fn placed(action: UiAction, confirm: ConfirmPlace) -> UiAction {
    match (confirm, action) {
        (ConfirmPlace::Right, UiAction::Accept) => UiAction::Back,
        (ConfirmPlace::Right, UiAction::Back) => UiAction::Accept,
        _ => action,
    }
}

fn input(action: UiAction, pressed: bool, time_ms: u32) -> ShellInput {
    ShellInput::Action {
        action,
        pressed,
        time_ms,
    }
}

/// The pressed inputs of every InputPlumber device.
#[derive(Debug, Default)]
pub struct Decoder {
    /// By [`action_of`] each held button, what its press did, which its release
    /// ends.
    devices: HashMap<String, HashMap<UiAction, UiAction>>,
}

impl Decoder {
    /// Decodes one `InputEvent` of `device`, whose button at `confirm`
    /// confirms, into the press or release it causes, if any; events Hearth
    /// has no use for yield nothing.
    pub fn decode(
        &mut self,
        device: &str,
        event: &str,
        value: f64,
        confirm: ConfirmPlace,
        time_ms: u32,
    ) -> Option<ShellInput> {
        let button = action_of(event)?;
        let held = self.devices.entry(device.to_owned()).or_default();
        if value == 0.0 {
            return held
                .remove(&button)
                .map(|action| input(action, false, time_ms));
        }
        let Entry::Vacant(entry) = held.entry(button) else {
            return None;
        };
        let action = *entry.insert(placed(button, confirm));
        Some(input(action, true, time_ms))
    }

    /// Whether a device holds down Guide.
    pub fn holds_guide(&self) -> bool {
        self.devices
            .values()
            .any(|held| held.contains_key(&UiAction::Guide))
    }

    /// Forgets every device for which `gone` holds, releasing what it held
    /// pressed, in no particular order.
    pub fn forget_where(&mut self, gone: impl Fn(&str) -> bool, time_ms: u32) -> Vec<ShellInput> {
        let mut released = Vec::new();
        self.devices.retain(|name, held| {
            if !gone(name) {
                return true;
            }
            released.extend(
                held.drain()
                    .map(|(_, action)| input(action, false, time_ms)),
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
        for (_, held) in self.devices.iter_mut().filter(|(name, _)| returned(name)) {
            held.retain(|button, action| {
                let movable = button.is_movable_button();
                if movable {
                    released.push(input(*action, false, time_ms));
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
            decoder.decode("pad", "ui_accept", 1.0, ConfirmPlace::Bottom, 7),
            Some(action(UiAction::Accept, true))
        );
        assert_eq!(
            decoder.decode("pad", "ui_accept", 1.0, ConfirmPlace::Bottom, 7),
            None
        );
        assert_eq!(
            decoder.decode("pad", "ui_accept", 0.0, ConfirmPlace::Bottom, 7),
            Some(action(UiAction::Accept, false))
        );
        assert_eq!(
            decoder.decode("pad", "ui_accept", 0.0, ConfirmPlace::Bottom, 7),
            None
        );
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
            ("ui_screenshot", UiAction::Capture),
        ];
        for (name, expected) in names {
            let mut decoder = Decoder::default();
            assert_eq!(
                decoder.decode("pad", name, 1.0, ConfirmPlace::Bottom, 7),
                Some(action(expected, true)),
                "{name}"
            );
        }
    }

    #[test]
    fn unused_events_are_dropped() {
        let mut decoder = Decoder::default();
        for name in [
            "ui_l3",
            "ui_r3",
            "ui_quick2",
            "ui_osk",
            "ui_volume_up",
            "ui_touch",
            "none",
            "custom",
        ] {
            assert_eq!(
                decoder.decode("pad", name, 1.0, ConfirmPlace::Bottom, 7),
                None,
                "{name}"
            );
        }
    }

    #[test]
    fn guide_is_held_until_its_release_or_its_device_goes() {
        let mut decoder = Decoder::default();
        decoder.decode("other", "ui_accept", 1.0, ConfirmPlace::Bottom, 7);
        assert!(!decoder.holds_guide());
        decoder.decode("pad", GUIDE_EVENT, 1.0, ConfirmPlace::Bottom, 7);
        assert!(decoder.holds_guide());
        decoder.decode("pad", GUIDE_EVENT, 0.0, ConfirmPlace::Bottom, 7);
        assert!(!decoder.holds_guide());

        decoder.decode("pad", GUIDE_EVENT, 1.0, ConfirmPlace::Bottom, 7);
        decoder.forget_where(|device| device == "pad", 7);
        assert!(!decoder.holds_guide());
    }

    #[test]
    fn devices_are_independent() {
        let mut decoder = Decoder::default();
        assert_eq!(
            decoder.decode("one", "ui_accept", 1.0, ConfirmPlace::Bottom, 7),
            Some(action(UiAction::Accept, true))
        );
        assert_eq!(
            decoder.decode("two", "ui_accept", 1.0, ConfirmPlace::Bottom, 7),
            Some(action(UiAction::Accept, true))
        );
        assert_eq!(
            decoder.decode("one", "ui_accept", 0.0, ConfirmPlace::Bottom, 7),
            Some(action(UiAction::Accept, false))
        );
        assert_eq!(
            decoder.decode("two", "ui_accept", 0.0, ConfirmPlace::Bottom, 7),
            Some(action(UiAction::Accept, false))
        );
    }

    #[test]
    fn forgetting_devices_releases_what_they_held() {
        let mut decoder = Decoder::default();
        decoder.decode("pad", "ui_guide", 1.0, ConfirmPlace::Bottom, 7);
        decoder.decode("pad", "ui_quick", 1.0, ConfirmPlace::Bottom, 7);
        decoder.decode("other", "ui_accept", 1.0, ConfirmPlace::Bottom, 7);
        let released = decoder.forget_where(|device| device == "pad", 7);
        assert_eq!(released.len(), 2);
        assert!(released.contains(&action(UiAction::Guide, false)));
        assert!(released.contains(&action(UiAction::Quick, false)));
        assert_eq!(decoder.forget_where(|device| device == "pad", 7), []);
        assert_eq!(
            decoder.decode("other", "ui_accept", 0.0, ConfirmPlace::Bottom, 7),
            Some(action(UiAction::Accept, false))
        );
    }

    #[test]
    fn forgetting_every_device_releases_what_they_held() {
        let mut decoder = Decoder::default();
        decoder.decode("pad", "ui_guide", 1.0, ConfirmPlace::Bottom, 7);
        decoder.decode("other", "ui_accept", 1.0, ConfirmPlace::Bottom, 7);
        let released = decoder.forget_all(7);
        assert_eq!(released.len(), 2);
        assert!(released.contains(&action(UiAction::Guide, false)));
        assert!(released.contains(&action(UiAction::Accept, false)));
        assert_eq!(decoder.forget_all(7), []);
        assert_eq!(
            decoder.decode("other", "ui_accept", 0.0, ConfirmPlace::Bottom, 7),
            None
        );
    }

    #[test]
    fn buttons_that_are_themselves_again_are_released() {
        let mut decoder = Decoder::default();
        for event in ["ui_accept", "ui_guide", "ui_right"] {
            decoder.decode("pad", event, 1.0, ConfirmPlace::Bottom, 7);
        }
        decoder.decode("other", "ui_accept", 1.0, ConfirmPlace::Bottom, 7);
        assert_eq!(
            decoder.forget_movable_buttons(|device| device == "pad", 7),
            [action(UiAction::Accept, false)]
        );
        assert_eq!(
            decoder.decode("pad", "ui_accept", 0.0, ConfirmPlace::Bottom, 7),
            None
        );
        assert_eq!(
            decoder.decode("pad", "ui_guide", 0.0, ConfirmPlace::Bottom, 7),
            Some(action(UiAction::Guide, false))
        );
        assert_eq!(
            decoder.decode("pad", "ui_right", 0.0, ConfirmPlace::Bottom, 7),
            Some(action(UiAction::Right, false))
        );
    }

    #[test]
    fn the_right_button_confirms_where_the_controller_says_so() {
        let mut decoder = Decoder::default();
        for (event, pressed) in [
            ("ui_accept", UiAction::Back),
            ("ui_back", UiAction::Accept),
            ("ui_context", UiAction::Context),
            ("ui_action", UiAction::Action),
        ] {
            assert_eq!(
                decoder.decode("pad", event, 1.0, ConfirmPlace::Right, 7),
                Some(action(pressed, true))
            );
        }
    }

    #[test]
    fn a_held_button_ends_what_it_began_when_another_confirms() {
        let mut decoder = Decoder::default();
        decoder.decode("pad", "ui_back", 1.0, ConfirmPlace::Right, 7);
        assert_eq!(
            decoder.decode("pad", "ui_back", 1.0, ConfirmPlace::Bottom, 7),
            None
        );
        assert_eq!(
            decoder.decode("pad", "ui_back", 0.0, ConfirmPlace::Bottom, 7),
            Some(action(UiAction::Accept, false))
        );
        assert_eq!(
            decoder.decode("pad", "ui_back", 1.0, ConfirmPlace::Bottom, 7),
            Some(action(UiAction::Back, true))
        );
    }
}
