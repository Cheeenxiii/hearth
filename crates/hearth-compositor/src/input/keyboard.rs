//! Keyboard keys (ADR 0011): which go to the shell and which to a client.

use std::sync::PoisonError;

use smithay::backend::input::KeyState;
use smithay::input::keyboard::{FilterResult, Keycode};
use smithay::utils::SERIAL_COUNTER;

use crate::input::{ShellInput, SystemKey, UiAction, is_super};
use crate::state::State;

impl State {
    /// Super goes to the shell as Guide and system keys go to the shell; other
    /// keys go to the focused client. Super is recognised before the keyboard
    /// state takes the key, so that its modifier never reaches a client.
    pub fn keyboard_key(&mut self, keycode: Keycode, key_state: KeyState, time_ms: u32) {
        let Some(keyboard) = self.hearth.seat.get_keyboard() else {
            return;
        };
        let pressed = key_state == KeyState::Pressed;
        let is_super = keyboard.with_xkb_state(self, |context| {
            let xkb = context.xkb().lock().unwrap_or_else(PoisonError::into_inner);
            is_super(xkb.raw_syms_for_key_in_layout(keycode, xkb.active_layout()))
        });
        if is_super {
            let guide = ShellInput::Action {
                action: UiAction::Guide,
                pressed,
                time_ms,
            };
            self.hearth.shell_input(guide, None);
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
