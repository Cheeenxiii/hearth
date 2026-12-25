//! Input focus (ADR 0011): where keyboard keys and controller actions go.
//!
//! Keyboards and touch screens are read through libinput by the DRM engine;
//! `touch` sends the touches to what is under them. Controllers belong
//! to InputPlumber: the compositor sets each composite device's intercept
//! mode from what is on screen and receives the intercepted actions.

pub mod actions;
pub mod buttons;
pub mod controllers;
pub mod inputplumber;
pub mod keyboard;
pub mod keyboards;
pub mod raw;
pub mod sources;
pub mod touch;

use smithay::input::keyboard::Keysym;
use smithay::reexports::rustix::time::{ClockId, clock_gettime};

/// Who receives controller input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControllerFocus {
    /// A game is the foreground and no overlay is mapped: the game reads
    /// InputPlumber's virtual gamepad; only HOME, and what is pressed while
    /// it is held, is intercepted.
    Game,
    /// Home is the foreground or an overlay is mapped: every gamepad event
    /// is intercepted and goes to the shell as actions.
    Shell,
}

/// A controller action, as `hearth_shell_v1.action` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiAction {
    Accept,
    Back,
    Context,
    Action,
    Option,
    Select,
    Up,
    Down,
    Left,
    Right,
    L1,
    R1,
    L2,
    R2,
    Guide,
    Quick,
    Capture,
}

impl UiAction {
    /// Whether the action reaches the shell whatever has focus: Guide, which
    /// InputPlumber intercepts in pass mode too, and the quick and capture
    /// buttons, which it reports in every mode (ADR 0012, 0086).
    pub fn reaches_shell_in_every_state(self) -> bool {
        matches!(self, UiAction::Guide | UiAction::Quick | UiAction::Capture)
    }

    /// Whether the action comes from a button that games may see as another
    /// ([`buttons::Position`]).
    pub fn is_movable_button(self) -> bool {
        match self {
            UiAction::Accept
            | UiAction::Back
            | UiAction::Context
            | UiAction::Action
            | UiAction::Option
            | UiAction::Select
            | UiAction::L1
            | UiAction::R1
            | UiAction::L2
            | UiAction::R2 => true,
            UiAction::Up
            | UiAction::Down
            | UiAction::Left
            | UiAction::Right
            | UiAction::Guide
            | UiAction::Quick
            | UiAction::Capture => false,
        }
    }
}

/// The labels printed on a controller's face buttons, as
/// `hearth_shell_v1.button_labels` names them.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ButtonLabels {
    /// Unknown: hints use position glyphs.
    #[default]
    Position,
    Xbox,
    PlayStation,
    Nintendo,
}

/// How the button that confirms is chosen, as
/// `hearth_shell_v1.confirm_choice` names it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmChoice {
    /// As the maker of the controller does.
    #[default]
    Follow,
    /// The bottom button of every controller.
    Bottom,
}

impl ConfirmChoice {
    /// The button that confirms on a controller with these labels.
    pub fn place(self, labels: ButtonLabels) -> ConfirmPlace {
        match (self, labels) {
            (Self::Follow, ButtonLabels::Nintendo) => ConfirmPlace::Right,
            _ => ConfirmPlace::Bottom,
        }
    }
}

/// The face button that confirms; the other of the two goes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmPlace {
    Bottom,
    Right,
}

/// A system key, as `hearth_shell_v1.system_key` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemKey {
    VolumeUp,
    VolumeDown,
    Power,
    Mute,
    BrightnessUp,
    BrightnessDown,
}

impl SystemKey {
    /// The system key a keyboard keysym stands for. Keysyms rather than
    /// key codes, so that keyboards that send these keys under other codes
    /// (through the hwdb) still work.
    pub fn from_keysym(keysym: Keysym) -> Option<SystemKey> {
        match keysym {
            Keysym::XF86_AudioRaiseVolume => Some(SystemKey::VolumeUp),
            Keysym::XF86_AudioLowerVolume => Some(SystemKey::VolumeDown),
            Keysym::XF86_PowerOff => Some(SystemKey::Power),
            Keysym::XF86_AudioMute => Some(SystemKey::Mute),
            Keysym::XF86_MonBrightnessUp => Some(SystemKey::BrightnessUp),
            Keysym::XF86_MonBrightnessDown => Some(SystemKey::BrightnessDown),
            _ => None,
        }
    }
}

/// An input event for the shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellInput {
    Action {
        action: UiAction,
        pressed: bool,
        time_ms: u32,
    },
    SystemKey {
        key: SystemKey,
        pressed: bool,
        time_ms: u32,
    },
}

/// The action a keyboard key goes to the shell as, whatever has focus: Guide
/// for Super, Capture for Print. `syms` are the key's keysyms at the first
/// level of the active layout: the key is recognised from the keymap before
/// the keyboard state takes it, so that Super's modifier never reaches a
/// client.
pub fn action_of_key(syms: &[Keysym]) -> Option<UiAction> {
    syms.iter().find_map(|&sym| match sym {
        Keysym::Super_L | Keysym::Super_R => Some(UiAction::Guide),
        Keysym::Print => Some(UiAction::Capture),
        _ => None,
    })
}

/// The controller an input comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputSource {
    /// Its composite device in InputPlumber.
    pub device: String,
    pub labels: ButtonLabels,
}

/// An input decoded from a controller's intercepted events, with its
/// controller when that is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControllerEvent {
    pub input: ShellInput,
    pub source: Option<InputSource>,
}

/// `CLOCK_MONOTONIC` in milliseconds, wrapping like Wayland timestamps.
pub fn monotonic_ms() -> u32 {
    let now = clock_gettime(ClockId::Monotonic);
    (now.tv_sec as u64)
        .wrapping_mul(1000)
        .wrapping_add(now.tv_nsec as u64 / 1_000_000) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn super_is_guide_and_print_is_capture() {
        for (keysym, action) in [
            (Keysym::Super_L, UiAction::Guide),
            (Keysym::Super_R, UiAction::Guide),
            (Keysym::Print, UiAction::Capture),
        ] {
            assert_eq!(action_of_key(&[keysym]), Some(action), "{keysym:?}");
        }
    }

    #[test]
    fn other_keys_are_no_action() {
        assert_eq!(action_of_key(&[]), None);
        for keysym in [
            Keysym::Meta_L,
            Keysym::Hyper_L,
            Keysym::Alt_L,
            Keysym::Control_L,
            Keysym::a,
            Keysym::XF86_AudioRaiseVolume,
        ] {
            assert_eq!(action_of_key(&[keysym]), None, "{keysym:?}");
        }
    }

    #[test]
    fn media_brightness_and_power_keys_are_system_keys() {
        let keys = [
            (Keysym::XF86_AudioRaiseVolume, SystemKey::VolumeUp),
            (Keysym::XF86_AudioLowerVolume, SystemKey::VolumeDown),
            (Keysym::XF86_PowerOff, SystemKey::Power),
            (Keysym::XF86_AudioMute, SystemKey::Mute),
            (Keysym::XF86_MonBrightnessUp, SystemKey::BrightnessUp),
            (Keysym::XF86_MonBrightnessDown, SystemKey::BrightnessDown),
        ];
        for (keysym, key) in keys {
            assert_eq!(SystemKey::from_keysym(keysym), Some(key));
        }
    }

    #[test]
    fn other_keys_reach_the_focused_client() {
        for keysym in [
            Keysym::Return,
            Keysym::Escape,
            Keysym::a,
            Keysym::Super_L,
            Keysym::XF86_AudioMicMute,
            Keysym::XF86_KbdBrightnessUp,
        ] {
            assert_eq!(SystemKey::from_keysym(keysym), None, "{keysym:?}");
        }
    }

    #[test]
    fn only_nintendo_controllers_confirm_with_the_right_button() {
        for (labels, place) in [
            (ButtonLabels::Position, ConfirmPlace::Bottom),
            (ButtonLabels::Xbox, ConfirmPlace::Bottom),
            (ButtonLabels::PlayStation, ConfirmPlace::Bottom),
            (ButtonLabels::Nintendo, ConfirmPlace::Right),
        ] {
            assert_eq!(ConfirmChoice::Follow.place(labels), place);
            assert_eq!(ConfirmChoice::Bottom.place(labels), ConfirmPlace::Bottom);
        }
    }
}
