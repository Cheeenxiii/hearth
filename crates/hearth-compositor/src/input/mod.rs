//! Input focus (ADR 0011): where keyboard keys and controller actions go.
//!
//! Keyboards are read through libinput by the DRM engine. Controllers belong
//! to InputPlumber: the compositor sets each composite device's intercept
//! mode from what is on screen and receives the intercepted actions.

pub mod actions;
pub mod inputplumber;

use smithay::input::keyboard::Keysym;
use smithay::reexports::rustix::time::{ClockId, clock_gettime};

/// Who receives controller input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControllerFocus {
    /// A game is the foreground and no overlay is mapped: the game reads
    /// InputPlumber's virtual gamepad; only HOME is intercepted.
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
}

/// A system key, as `hearth_shell_v1.system_key` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemKey {
    VolumeUp,
    VolumeDown,
    Power,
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

/// `CLOCK_MONOTONIC` in milliseconds, wrapping like Wayland timestamps.
pub fn monotonic_ms() -> u32 {
    let now = clock_gettime(ClockId::Monotonic);
    (now.tv_sec as u64)
        .wrapping_mul(1000)
        .wrapping_add(now.tv_nsec as u64 / 1_000_000) as u32
}
