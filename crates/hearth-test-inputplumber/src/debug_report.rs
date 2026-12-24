//! The reports of the fake debug target, in InputPlumber's unified gamepad
//! format.
//!
//! The capability report lays values out as InputPlumber does: the sticks,
//! then the triggers, then one bit for each button. A data report is the
//! 6-byte header followed by 62 bytes of data.

/// A button of a gamepad, by its capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum GamepadButton {
    South = 0x130,
    East = 0x131,
    West = 0x133,
    North = 0x134,
    L1 = 0x136,
    R1 = 0x137,
    L3 = 0x13d,
    R3 = 0x13e,
    Select = 0x13a,
    Start = 0x13b,
    DpadUp = 0x220,
    DpadDown = 0x221,
    DpadLeft = 0x222,
    DpadRight = 0x223,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamepadAxis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    L2,
    R2,
}

const CAPABILITY_REPORT: u8 = 0x01;
const DATA_REPORT: u8 = 0x02;
const HEADER_LEN: usize = 6;
const DATA_LEN: usize = 62;

const VALUE_BOOL: u8 = 0x01;
const VALUE_UINT8: u8 = 0x02;
const VALUE_UINT16_VECTOR2: u8 = 0x13;

const LEFT_STICK: u16 = 0x400;
const RIGHT_STICK: u16 = 0x401;
const LEFT_TRIGGER: u16 = 0x500;
const RIGHT_TRIGGER: u16 = 0x501;

/// The buttons, in the order of the report's bits.
const BUTTONS: [GamepadButton; 14] = [
    GamepadButton::South,
    GamepadButton::East,
    GamepadButton::West,
    GamepadButton::North,
    GamepadButton::L1,
    GamepadButton::R1,
    GamepadButton::L3,
    GamepadButton::R3,
    GamepadButton::Select,
    GamepadButton::Start,
    GamepadButton::DpadUp,
    GamepadButton::DpadDown,
    GamepadButton::DpadLeft,
    GamepadButton::DpadRight,
];

const LEFT_STICK_BIT: usize = 0;
const RIGHT_STICK_BIT: usize = 32;
const LEFT_TRIGGER_BIT: usize = 64;
const RIGHT_TRIGGER_BIT: usize = 72;
const FIRST_BUTTON_BIT: usize = 80;

fn button_bit(button: GamepadButton) -> usize {
    FIRST_BUTTON_BIT + BUTTONS.iter().position(|&it| it == button).unwrap_or(0)
}

/// The capability report of a gamepad that has every button, stick and
/// trigger.
pub fn capabilities() -> Vec<u8> {
    let mut entries = vec![
        (LEFT_STICK, VALUE_UINT16_VECTOR2, LEFT_STICK_BIT),
        (RIGHT_STICK, VALUE_UINT16_VECTOR2, RIGHT_STICK_BIT),
        (LEFT_TRIGGER, VALUE_UINT8, LEFT_TRIGGER_BIT),
        (RIGHT_TRIGGER, VALUE_UINT8, RIGHT_TRIGGER_BIT),
    ];
    entries.extend(
        BUTTONS
            .iter()
            .map(|&button| (button as u16, VALUE_BOOL, button_bit(button))),
    );

    let mut report = vec![1, 0, CAPABILITY_REPORT, entries.len() as u8];
    for (id, value_type, bit) in entries {
        report.extend(id.to_le_bytes());
        report.push(value_type);
        report.extend((bit as u16).to_le_bytes());
    }
    report
}

/// A data report with `pressed` buttons held and the given axes moved; every
/// other button and axis is at rest.
pub fn report(pressed: &[GamepadButton], axes: &[(GamepadAxis, f64)]) -> Vec<u8> {
    let mut report = vec![0; HEADER_LEN + DATA_LEN];
    report[..3].copy_from_slice(&[1, 0, DATA_REPORT]);
    let data = &mut report[HEADER_LEN..];

    let mut sticks = [0.0; 4];
    for &(axis, value) in axes {
        match axis {
            GamepadAxis::LeftX => sticks[0] = value,
            GamepadAxis::LeftY => sticks[1] = value,
            GamepadAxis::RightX => sticks[2] = value,
            GamepadAxis::RightY => sticks[3] = value,
            GamepadAxis::L2 => data[LEFT_TRIGGER_BIT / 8] = trigger(value),
            GamepadAxis::R2 => data[RIGHT_TRIGGER_BIT / 8] = trigger(value),
        }
    }
    for (bit, pair) in [LEFT_STICK_BIT, RIGHT_STICK_BIT]
        .into_iter()
        .zip(sticks.chunks_exact(2))
    {
        for (slot, &value) in pair.iter().enumerate() {
            let at = bit / 8 + slot * 2;
            data[at..at + 2].copy_from_slice(&stick(value).to_le_bytes());
        }
    }
    for &button in pressed {
        let bit = button_bit(button);
        data[bit / 8] |= 1 << (bit % 8);
    }
    report
}

/// InputPlumber's encoding of a stick: `(value + 1) / 2 * 65535`, truncated.
fn stick(value: f64) -> u16 {
    ((value + 1.0) / 2.0 * f64::from(u16::MAX)) as u16
}

/// InputPlumber's encoding of a trigger: `value * 255`, truncated.
fn trigger(value: f64) -> u8 {
    (value * 255.0) as u8
}
