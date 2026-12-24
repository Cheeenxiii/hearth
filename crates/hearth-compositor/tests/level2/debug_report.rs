//! The reports of the fake debug target, in the words of the shell protocol.

use hearth_test_inputplumber::{GamepadAxis, GamepadButton};

use crate::client::{Axis, Button};

/// A data report with `pressed` buttons held and the given axes moved; every
/// other button and axis is at rest.
pub fn report(pressed: &[Button], axes: &[(Axis, f64)]) -> Vec<u8> {
    let pressed: Vec<_> = pressed
        .iter()
        .map(|&button| gamepad_button(button))
        .collect();
    let axes: Vec<_> = axes
        .iter()
        .map(|&(axis, value)| (gamepad_axis(axis), value))
        .collect();
    hearth_test_inputplumber::report(&pressed, &axes)
}

fn gamepad_button(button: Button) -> GamepadButton {
    match button {
        Button::South => GamepadButton::South,
        Button::East => GamepadButton::East,
        Button::North => GamepadButton::North,
        Button::West => GamepadButton::West,
        Button::L1 => GamepadButton::L1,
        Button::R1 => GamepadButton::R1,
        Button::L3 => GamepadButton::L3,
        Button::R3 => GamepadButton::R3,
        Button::Select => GamepadButton::Select,
        Button::Start => GamepadButton::Start,
        Button::DpadUp => GamepadButton::DpadUp,
        Button::DpadDown => GamepadButton::DpadDown,
        Button::DpadLeft => GamepadButton::DpadLeft,
        Button::DpadRight => GamepadButton::DpadRight,
    }
}

fn gamepad_axis(axis: Axis) -> GamepadAxis {
    match axis {
        Axis::LeftX => GamepadAxis::LeftX,
        Axis::LeftY => GamepadAxis::LeftY,
        Axis::RightX => GamepadAxis::RightX,
        Axis::RightY => GamepadAxis::RightY,
        Axis::L2 => GamepadAxis::L2,
        Axis::R2 => GamepadAxis::R2,
    }
}
