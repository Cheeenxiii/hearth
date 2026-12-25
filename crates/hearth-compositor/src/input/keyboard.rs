//! Keyboard keys (ADR 0011): which go to the shell and which to a client.

use std::sync::PoisonError;

use smithay::backend::input::KeyState;
use smithay::input::keyboard::{FilterResult, Keycode};
use smithay::utils::SERIAL_COUNTER;

use crate::input::{ShellInput, SystemKey, action_of_key};
use crate::state::State;

impl State {
    /// Super and Print go to the shell as Guide and Capture, and system keys go
    /// to the shell; other keys go to the focused client.
    pub fn keyboard_key(&mut self, keycode: Keycode, key_state: KeyState, time_ms: u32) {
        let Some(keyboard) = self.hearth.seat.get_keyboard() else {
            return;
        };
        let pressed = key_state == KeyState::Pressed;
        let action = keyboard.with_xkb_state(self, |context| {
            let xkb = context.xkb().lock().unwrap_or_else(PoisonError::into_inner);
            action_of_key(xkb.raw_syms_for_key_in_layout(keycode, xkb.active_layout()))
        });
        if let Some(action) = action {
            let input = ShellInput::Action {
                action,
                pressed,
                time_ms,
            };
            self.hearth.shell_input(input, None);
            return;
        }
        let system_key = keyboard.input(
            self,
            keycode,
            key_state,
            SERIAL_COUNTER.next_serial(),
            time_ms,
            |_, _, keysym| match SystemKey::from_keysym(keysym.modified_sym()) {
                Some(key) => FilterResult::Intercept(key),
                None => FilterResult::Forward,
            },
        );
        if let Some(key) = system_key {
            let input = ShellInput::SystemKey {
                key,
                pressed,
                time_ms,
            };
            self.hearth.shell_input(input, None);
        }
    }
}
