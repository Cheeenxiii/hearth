//! Keyboard keys (ADR 0011): which go to the shell and which to a client.

use std::sync::PoisonError;

use smithay::backend::input::KeyState;
use smithay::input::keyboard::{FilterResult, Keycode, Keysym};
use smithay::utils::SERIAL_COUNTER;

use crate::input::{ShellInput, SystemKey, UiAction, is_super};
use crate::state::State;

impl State {
    /// Follows a key of the input device `device`. The keys of a keyboard that
    /// is folded back are dropped, but for those of the buttons on the side of
    /// the machine, which may be wired as part of it.
    pub fn keyboard_key(
        &mut self,
        device: &str,
        keycode: Keycode,
        key_state: KeyState,
        time_ms: u32,
    ) {
        let on_the_side = self
            .key_syms(keycode)
            .into_iter()
            .filter_map(SystemKey::from_keysym)
            .any(SystemKey::is_on_the_side);
        if on_the_side || self.hearth.keyboards.takes(device, keycode, key_state) {
            self.type_key(keycode, key_state, time_ms);
        }
    }

    /// The keysyms of a key at the first level of the active layout.
    fn key_syms(&mut self, keycode: Keycode) -> Vec<Keysym> {
        let Some(keyboard) = self.hearth.seat.get_keyboard() else {
            return Vec::new();
        };
        keyboard.with_xkb_state(self, |context| {
            let xkb = context.xkb().lock().unwrap_or_else(PoisonError::into_inner);
            xkb.raw_syms_for_key_in_layout(keycode, xkb.active_layout())
                .to_vec()
        })
    }

    /// Super goes to the shell as Guide and system keys go to the shell; other
    /// keys go to the focused client. Super is recognised before the keyboard
    /// state takes the key, so that its modifier never reaches a client. Every
    /// key is activity but the power key, which must not light a screen it is
    /// about to turn off.
    pub(super) fn type_key(&mut self, keycode: Keycode, key_state: KeyState, time_ms: u32) {
        if self.send_key(keycode, key_state, time_ms) != Some(SystemKey::Power) {
            self.hearth.player_active();
        }
    }

    /// Returns the system key, if it is one.
    fn send_key(
        &mut self,
        keycode: Keycode,
        key_state: KeyState,
        time_ms: u32,
    ) -> Option<SystemKey> {
        let keyboard = self.hearth.seat.get_keyboard()?;
        let pressed = key_state == KeyState::Pressed;
        if is_super(&self.key_syms(keycode)) {
            let guide = ShellInput::Action {
                action: UiAction::Guide,
                pressed,
                time_ms,
            };
            self.hearth.shell_input(guide, None);
            return None;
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
        system_key
    }
}
