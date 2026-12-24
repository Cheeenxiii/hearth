//! The protocols for text: `text-input-v3` as a program with fields, and an
//! input method with a virtual keyboard as the shell.

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;

use anyhow::Context;
use rustix::fs::{MemfdFlags, memfd_create};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_keyboard::{KeyState, KeymapFormat};
use wayland_client::protocol::wl_region::WlRegion;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{self, ZwpTextInputV3};
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_method_manager_v2::ZwpInputMethodManagerV2;
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_method_v2::{
    self, ZwpInputMethodV2,
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;

use super::{Client, ClientState, Window};

/// A keymap with one key, Enter.
const KEYMAP: &str = r#"xkb_keymap {
    xkb_keycodes { minimum = 8; maximum = 255; <RTRN> = 36; };
    xkb_types { include "complete" };
    xkb_compat { include "complete" };
    xkb_symbols { key <RTRN> { [ Return ] }; };
};
"#;

/// The evdev code of the key of `KEYMAP`.
pub const ENTER: u32 = 28;

/// What a text input or an input method was told, in arrival order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextEvent {
    /// The text input may ask for text: its surface has the keyboard focus.
    Enter,
    Leave,
    Committed(String),
    /// The input method has a field to type into.
    Activated,
    Deactivated,
    /// What came before applies together. A text input is also told how many
    /// commits the compositor has seen from it.
    Done(Option<u32>),
}

impl Client {
    pub fn bind_text_input(&mut self) -> anyhow::Result<ZwpTextInputV3> {
        let qh = self.queue.handle();
        let seat: WlSeat = self.globals_list.bind(&qh, 1..=7, ())?;
        let manager: ZwpTextInputManagerV3 = self.globals_list.bind(&qh, 1..=1, ())?;
        let text_input = manager.get_text_input(&seat, &qh, ());
        self.roundtrip()?;
        Ok(text_input)
    }

    pub fn bind_input_method(&mut self) -> anyhow::Result<ZwpInputMethodV2> {
        let qh = self.queue.handle();
        let seat: WlSeat = self.globals_list.bind(&qh, 1..=7, ())?;
        let manager: ZwpInputMethodManagerV2 = self.globals_list.bind(&qh, 1..=1, ())?;
        let input_method = manager.get_input_method(&seat, &qh, ());
        self.roundtrip()?;
        Ok(input_method)
    }

    /// Presses and releases Enter on a virtual keyboard.
    pub fn type_enter(&mut self) -> anyhow::Result<()> {
        let qh = self.queue.handle();
        let seat: WlSeat = self.globals_list.bind(&qh, 1..=7, ())?;
        let manager: ZwpVirtualKeyboardManagerV1 = self.globals_list.bind(&qh, 1..=1, ())?;
        let keyboard: ZwpVirtualKeyboardV1 = manager.create_virtual_keyboard(&seat, &qh, ());
        let mut keymap = File::from(memfd_create("hearth-level2", MemfdFlags::CLOEXEC)?);
        keymap.write_all(KEYMAP.as_bytes())?;
        keymap.write_all(&[0])?;
        let size = u32::try_from(KEYMAP.len() + 1).context("the keymap is too large")?;
        keyboard.keymap(KeymapFormat::XkbV1 as u32, keymap.as_fd(), size);
        for state in [KeyState::Pressed, KeyState::Released] {
            keyboard.key(0, ENTER, state as u32);
        }
        self.roundtrip()?;
        keyboard.destroy();
        Ok(())
    }

    /// Lets input on `window` only inside `rect` (x, y, width, height).
    pub fn set_input_region(
        &mut self,
        window: &Window,
        (x, y, width, height): (i32, i32, i32, i32),
    ) -> anyhow::Result<()> {
        let compositor: &WlCompositor = &self.globals.compositor;
        let region = compositor.create_region(&self.queue.handle(), ());
        region.add(x, y, width, height);
        window.surface.set_input_region(Some(&region));
        window.surface.commit();
        region.destroy();
        self.roundtrip()
    }

    /// The events of the text input and the input method since the last call,
    /// once the compositor has processed everything sent so far.
    pub fn take_text_events(&mut self) -> anyhow::Result<Vec<TextEvent>> {
        self.roundtrip()?;
        Ok(std::mem::take(&mut self.state.text_events))
    }
}

impl Dispatch<ZwpTextInputV3, ()> for ClientState {
    fn event(
        state: &mut Self,
        _: &ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        state.text_events.push(match event {
            zwp_text_input_v3::Event::Enter { .. } => TextEvent::Enter,
            zwp_text_input_v3::Event::Leave { .. } => TextEvent::Leave,
            zwp_text_input_v3::Event::CommitString { text } => {
                TextEvent::Committed(text.unwrap_or_default())
            }
            zwp_text_input_v3::Event::Done { serial } => TextEvent::Done(Some(serial)),
            _ => return,
        });
    }
}

impl Dispatch<ZwpInputMethodV2, ()> for ClientState {
    fn event(
        state: &mut Self,
        _: &ZwpInputMethodV2,
        event: zwp_input_method_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        state.text_events.push(match event {
            zwp_input_method_v2::Event::Activate => TextEvent::Activated,
            zwp_input_method_v2::Event::Deactivate => TextEvent::Deactivated,
            zwp_input_method_v2::Event::Done => TextEvent::Done(None),
            _ => return,
        });
    }
}

delegate_noop!(ClientState: ignore WlRegion);
delegate_noop!(ClientState: ZwpTextInputManagerV3);
delegate_noop!(ClientState: ZwpInputMethodManagerV2);
delegate_noop!(ClientState: ZwpVirtualKeyboardManagerV1);
delegate_noop!(ClientState: ZwpVirtualKeyboardV1);
