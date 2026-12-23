//! Where controller actions, keyboard keys and system keys become inputs of
//! the state machine, and where event times meet the shell's clock.
//!
//! Controller actions come from the compositor (`hearth_shell_v1.action`).
//! Keyboards that InputPlumber does not manage reach the focused shell
//! window as ordinary key events and navigate the same way.

use crate::state::text_entry::{self, Edit};
use crate::state::{Action, Input, Level, LevelKey};

pub use crate::bridge::input::{DisplayInfo, GameButton, Key, ShellAction, SystemKey};

/// The shell's action for a compositor action; `None` for values the protocol
/// does not define.
pub fn from_action(action: ShellAction) -> Option<Action> {
    match action {
        ShellAction::Accept => Some(Action::Accept),
        ShellAction::Back => Some(Action::Back),
        ShellAction::Up => Some(Action::Up),
        ShellAction::Down => Some(Action::Down),
        ShellAction::Left => Some(Action::Left),
        ShellAction::Right => Some(Action::Right),
        ShellAction::Guide => Some(Action::Guide),
        ShellAction::Quick => Some(Action::Quick),
        ShellAction::Context => Some(Action::Context),
        ShellAction::Action => Some(Action::Action),
        ShellAction::Option => Some(Action::Option),
        ShellAction::L1 => Some(Action::L1),
        ShellAction::R1 => Some(Action::R1),
        ShellAction::L2 => Some(Action::L2),
        ShellAction::R2 => Some(Action::R2),
        ShellAction::L3 => Some(Action::L3),
        ShellAction::R3 => Some(Action::R3),
        ShellAction::Select => Some(Action::Select),
        _ => None,
    }
}

/// The shell's action for a keyboard key; `None` for other keys. Super
/// never reaches the shell as a key: the compositor sends it as `guide`.
pub fn from_key(key: Key) -> Option<Action> {
    match key {
        Key::Return | Key::Enter => Some(Action::Accept),
        Key::Escape => Some(Action::Back),
        Key::Up => Some(Action::Up),
        Key::Down => Some(Action::Down),
        Key::Left => Some(Action::Left),
        Key::Right => Some(Action::Right),
        _ => None,
    }
}

/// What a keyboard key does in text entry: `text` is what it types.
pub fn typing_from_key(key: Key, text: &str, pressed: bool) -> Vec<text_entry::Input> {
    let edit = |edit| vec![text_entry::Input::Edit { edit, pressed }];
    match key {
        Key::Backspace => edit(Edit::Backspace),
        Key::Delete => edit(Edit::Delete),
        Key::Left => edit(Edit::Left),
        Key::Right => edit(Edit::Right),
        Key::Home => edit(Edit::Home),
        Key::End => edit(Edit::End),
        _ if !pressed => Vec::new(),
        Key::Return | Key::Enter => vec![text_entry::Input::Done],
        Key::Escape => vec![text_entry::Input::Cancel],
        // The other keys without a character give none, or a control one.
        _ => text
            .chars()
            .filter(|c| !c.is_control())
            .map(text_entry::Input::Typed)
            .collect(),
    }
}

/// The input for a system key; `None` for values the protocol does not
/// define.
pub fn from_system_key(key: SystemKey, pressed: bool) -> Option<Input> {
    let step = |level, up| LevelKey::Step { level, up };
    let key = match key {
        SystemKey::Power => return Some(Input::PowerKey { pressed }),
        SystemKey::VolumeUp => step(Level::Volume, true),
        SystemKey::VolumeDown => step(Level::Volume, false),
        SystemKey::Mute => LevelKey::Mute,
        SystemKey::BrightnessUp => step(Level::Brightness, true),
        SystemKey::BrightnessDown => step(Level::Brightness, false),
        _ => return None,
    };
    Some(Input::LevelKey { key, pressed })
}

/// CLOCK_MONOTONIC in milliseconds, the clock of the protocol's `time`
/// arguments and of [`crate::state::Input`].
pub fn now_ms() -> u64 {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    let seconds = u64::try_from(now.tv_sec).unwrap_or_default();
    let millis = u64::try_from(now.tv_nsec / 1_000_000).unwrap_or_default();
    seconds * 1000 + millis
}

/// Extends a 32-bit event time (Wayland times wrap every 49.7 days) to the
/// shell's 64-bit clock, given the current time: the result is the instant
/// closest to `now_ms` with those low 32 bits.
pub fn event_time(time_ms: u32, now_ms: u64) -> u64 {
    // Truncation keeps the low 32 bits, the part both clocks share.
    let age = (now_ms as u32).wrapping_sub(time_ms) as i32;
    now_ms.saturating_add_signed(-i64::from(age))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads an enum of the protocol XML, so that a renumbered entry fails
    /// here and not only in the C++ build.
    fn protocol_enum(name: &str) -> Vec<(String, u32)> {
        let xml = include_str!("../../../protocols/wayland/hearth-shell-v1.xml");
        let Some(start) = xml.find(&format!("<enum name=\"{name}\">")) else {
            return Vec::new();
        };
        let section = &xml[start..];
        let section = &section[..section.find("</enum>").unwrap_or(section.len())];
        section
            .split("<entry ")
            .skip(1)
            .filter_map(|entry| {
                let attribute = |name: &str| {
                    let start = entry.find(&format!("{name}=\""))? + name.len() + 2;
                    let end = start + entry[start..].find('"')?;
                    Some(entry[start..end].to_owned())
                };
                Some((attribute("name")?, attribute("value")?.parse().ok()?))
            })
            .collect()
    }

    #[test]
    fn shell_actions_match_the_protocol() {
        let expected = [
            ("accept", ShellAction::Accept),
            ("back", ShellAction::Back),
            ("context", ShellAction::Context),
            ("action", ShellAction::Action),
            ("option", ShellAction::Option),
            ("select", ShellAction::Select),
            ("up", ShellAction::Up),
            ("down", ShellAction::Down),
            ("left", ShellAction::Left),
            ("right", ShellAction::Right),
            ("l1", ShellAction::L1),
            ("r1", ShellAction::R1),
            ("l2", ShellAction::L2),
            ("r2", ShellAction::R2),
            ("guide", ShellAction::Guide),
            ("quick", ShellAction::Quick),
            ("l3", ShellAction::L3),
            ("r3", ShellAction::R3),
        ];
        let actual = protocol_enum("action");
        assert_eq!(actual.len(), expected.len());
        for ((name, value), (expected_name, action)) in actual.iter().zip(expected) {
            assert_eq!(name, expected_name);
            assert_eq!(*value, action.repr, "{name}");
        }
    }

    #[test]
    fn system_keys_match_the_protocol() {
        let expected = [
            ("volume_up", SystemKey::VolumeUp),
            ("volume_down", SystemKey::VolumeDown),
            ("power", SystemKey::Power),
            ("mute", SystemKey::Mute),
            ("brightness_up", SystemKey::BrightnessUp),
            ("brightness_down", SystemKey::BrightnessDown),
        ];
        let actual = protocol_enum("system_key");
        assert_eq!(actual.len(), expected.len());
        for ((name, value), (expected_name, key)) in actual.iter().zip(expected) {
            assert_eq!(name, expected_name);
            assert_eq!(*value, key.repr, "{name}");
        }
    }

    #[test]
    fn every_system_key_reaches_the_state() {
        assert_eq!(
            from_system_key(SystemKey::Power, true),
            Some(Input::PowerKey { pressed: true })
        );
        let step = |level, up| LevelKey::Step { level, up };
        for (system_key, key) in [
            (SystemKey::VolumeUp, step(Level::Volume, true)),
            (SystemKey::VolumeDown, step(Level::Volume, false)),
            (SystemKey::Mute, LevelKey::Mute),
            (SystemKey::BrightnessUp, step(Level::Brightness, true)),
            (SystemKey::BrightnessDown, step(Level::Brightness, false)),
        ] {
            for pressed in [true, false] {
                assert_eq!(
                    from_system_key(system_key, pressed),
                    Some(Input::LevelKey { key, pressed })
                );
            }
        }
        assert_eq!(from_system_key(SystemKey { repr: 99 }, true), None);
    }

    #[test]
    fn every_action_maps() {
        assert_eq!(from_action(ShellAction::Accept), Some(Action::Accept));
        assert_eq!(from_action(ShellAction::Back), Some(Action::Back));
        assert_eq!(from_action(ShellAction::Up), Some(Action::Up));
        assert_eq!(from_action(ShellAction::Down), Some(Action::Down));
        assert_eq!(from_action(ShellAction::Left), Some(Action::Left));
        assert_eq!(from_action(ShellAction::Right), Some(Action::Right));
        assert_eq!(from_action(ShellAction::Guide), Some(Action::Guide));
        assert_eq!(from_action(ShellAction::Quick), Some(Action::Quick));
        assert_eq!(from_action(ShellAction::Context), Some(Action::Context));
        assert_eq!(from_action(ShellAction::Action), Some(Action::Action));
        assert_eq!(from_action(ShellAction::Option), Some(Action::Option));
        assert_eq!(from_action(ShellAction::L1), Some(Action::L1));
        assert_eq!(from_action(ShellAction::R1), Some(Action::R1));
        assert_eq!(from_action(ShellAction::L2), Some(Action::L2));
        assert_eq!(from_action(ShellAction::R2), Some(Action::R2));
        assert_eq!(from_action(ShellAction::L3), Some(Action::L3));
        assert_eq!(from_action(ShellAction::R3), Some(Action::R3));
        assert_eq!(from_action(ShellAction::Select), Some(Action::Select));
        assert_eq!(from_action(ShellAction { repr: 99 }), None);
    }

    #[test]
    fn keyboard_keys_navigate_like_a_controller() {
        assert_eq!(from_key(Key::Return), Some(Action::Accept));
        assert_eq!(from_key(Key::Enter), Some(Action::Accept));
        assert_eq!(from_key(Key::Escape), Some(Action::Back));
        assert_eq!(from_key(Key::Up), Some(Action::Up));
        assert_eq!(from_key(Key::Down), Some(Action::Down));
        assert_eq!(from_key(Key::Left), Some(Action::Left));
        assert_eq!(from_key(Key::Right), Some(Action::Right));
        // Qt::Key_A
        assert_eq!(from_key(Key { repr: 0x41 }), None);
    }

    #[test]
    fn keyboard_keys_type_in_text_entry() {
        use text_entry::Input as Typing;

        let left = |pressed| Typing::Edit {
            edit: Edit::Left,
            pressed,
        };
        assert_eq!(typing_from_key(Key::Left, "", true), [left(true)]);
        assert_eq!(typing_from_key(Key::Left, "", false), [left(false)]);
        assert_eq!(typing_from_key(Key::Enter, "\r", true), [Typing::Done]);
        assert_eq!(typing_from_key(Key::Enter, "\r", false), []);
        assert_eq!(
            typing_from_key(Key::Escape, "\u{1b}", true),
            [Typing::Cancel]
        );
        assert_eq!(typing_from_key(Key::Up, "", true), []);
        // Qt::Key_Tab and Qt::Key_E
        assert_eq!(typing_from_key(Key { repr: 0x0100_0001 }, "\t", true), []);
        let e = Key { repr: 0x45 };
        assert_eq!(typing_from_key(e, "é", true), [Typing::Typed('é')]);
        assert_eq!(typing_from_key(e, "é", false), []);
    }

    #[test]
    fn event_times_extend_to_the_instant_closest_to_now() {
        assert_eq!(event_time(990, 1000), 990);
        assert_eq!(event_time(1010, 1000), 1010, "slightly ahead of now");
        let wrap = 1u64 << 32;
        assert_eq!(event_time(u32::MAX - 9, 3 * wrap + 5), 3 * wrap - 10);
        assert_eq!(event_time(5, 3 * wrap - 10), 3 * wrap + 5);
        assert_eq!(event_time(u32::MAX, 3), 0, "never before boot");
    }

    #[test]
    fn the_clock_is_monotonic() {
        let first = now_ms();
        assert!(now_ms() >= first);
    }
}
