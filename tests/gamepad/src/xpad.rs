//! The state of a wired Xbox 360 controller and its input report, as the
//! kernel's xpad driver reads it (`xpad360_process_packet` in
//! `drivers/input/joystick/xpad.c`).

use evdev::{AbsoluteAxisCode, EventType, InputEvent, KeyCode};

/// Length of the input report.
pub const REPORT_LEN: usize = 20;

/// Each button with the byte and bit of the report that carries it.
pub const BUTTONS: [(KeyCode, usize, u8); 11] = [
    (KeyCode::BTN_START, 2, 4),
    (KeyCode::BTN_SELECT, 2, 5),
    (KeyCode::BTN_THUMBL, 2, 6),
    (KeyCode::BTN_THUMBR, 2, 7),
    (KeyCode::BTN_TL, 3, 0),
    (KeyCode::BTN_TR, 3, 1),
    (KeyCode::BTN_MODE, 3, 2),
    (KeyCode::BTN_SOUTH, 3, 4),
    (KeyCode::BTN_EAST, 3, 5),
    (KeyCode::BTN_NORTH, 3, 6),
    (KeyCode::BTN_WEST, 3, 7),
];

/// Each axis with the range of its event values.
pub const AXES: [(AbsoluteAxisCode, i32, i32); 8] = [
    (AbsoluteAxisCode::ABS_X, -32768, 32767),
    (AbsoluteAxisCode::ABS_Y, -32768, 32767),
    (AbsoluteAxisCode::ABS_RX, -32768, 32767),
    (AbsoluteAxisCode::ABS_RY, -32768, 32767),
    (AbsoluteAxisCode::ABS_Z, 0, 255),
    (AbsoluteAxisCode::ABS_RZ, 0, 255),
    (AbsoluteAxisCode::ABS_HAT0X, -1, 1),
    (AbsoluteAxisCode::ABS_HAT0Y, -1, 1),
];

/// The range of `axis`, if the controller has it.
pub fn axis_range(axis: AbsoluteAxisCode) -> Option<(i32, i32)> {
    AXES.iter()
        .find(|(code, ..)| *code == axis)
        .map(|&(_, min, max)| (min, max))
}

/// What the controller holds, in the event values the driver reports.
#[derive(Debug, Default)]
pub struct Pad {
    pressed: Vec<KeyCode>,
    axes: [i32; AXES.len()],
}

impl Pad {
    /// Takes in an event that `recording.rs` checked against [`BUTTONS`] and [`AXES`].
    pub fn apply(&mut self, event: &InputEvent) {
        if event.event_type() == EventType::KEY {
            let button = KeyCode(event.code());
            self.pressed.retain(|held| *held != button);
            if event.value() == 1 {
                self.pressed.push(button);
            }
        } else if let Some(index) = AXES.iter().position(|(axis, ..)| axis.0 == event.code()) {
            self.axes[index] = event.value();
        }
    }

    fn axis(&self, axis: AbsoluteAxisCode) -> i32 {
        AXES.iter()
            .position(|(code, ..)| *code == axis)
            .map_or(0, |index| self.axes[index])
    }

    /// The input report the driver turns into this state. The driver reports the
    /// D-pad as the hat axes and inverts the vertical axes of both sticks.
    pub fn report(&self) -> [u8; REPORT_LEN] {
        let mut report = [0; REPORT_LEN];
        report[1] = REPORT_LEN as u8;
        for (button, byte, bit) in BUTTONS {
            if self.pressed.contains(&button) {
                report[byte] |= 1 << bit;
            }
        }
        let hat_x = self.axis(AbsoluteAxisCode::ABS_HAT0X);
        let hat_y = self.axis(AbsoluteAxisCode::ABS_HAT0Y);
        for (on, bit) in [
            (hat_y < 0, 0),
            (hat_y > 0, 1),
            (hat_x < 0, 2),
            (hat_x > 0, 3),
        ] {
            if on {
                report[2] |= 1 << bit;
            }
        }
        report[4] = trigger(self.axis(AbsoluteAxisCode::ABS_Z));
        report[5] = trigger(self.axis(AbsoluteAxisCode::ABS_RZ));
        let sticks = [
            (6, stick(self.axis(AbsoluteAxisCode::ABS_X))),
            (8, !stick(self.axis(AbsoluteAxisCode::ABS_Y))),
            (10, stick(self.axis(AbsoluteAxisCode::ABS_RX))),
            (12, !stick(self.axis(AbsoluteAxisCode::ABS_RY))),
        ];
        for (offset, value) in sticks {
            report[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
        }
        report
    }
}

fn trigger(value: i32) -> u8 {
    u8::try_from(value.clamp(0, 255)).unwrap_or_default()
}

fn stick(value: i32) -> i16 {
    i16::try_from(value.clamp(i16::MIN.into(), i16::MAX.into())).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, value: i32) -> InputEvent {
        InputEvent::new(EventType::KEY.0, code.code(), value)
    }

    fn abs(code: AbsoluteAxisCode, value: i32) -> InputEvent {
        InputEvent::new(EventType::ABSOLUTE.0, code.0, value)
    }

    #[test]
    fn a_neutral_pad_reports_only_its_header() {
        let mut expected = [0; REPORT_LEN];
        expected[1] = 20;
        expected[8..10].copy_from_slice(&(-1i16).to_le_bytes());
        expected[12..14].copy_from_slice(&(-1i16).to_le_bytes());
        assert_eq!(Pad::default().report(), expected);
    }

    #[test]
    fn buttons_hat_triggers_and_sticks_land_where_xpad_reads_them() {
        let mut pad = Pad::default();
        for event in [
            key(KeyCode::BTN_SOUTH, 1),
            key(KeyCode::BTN_MODE, 1),
            key(KeyCode::BTN_START, 1),
            abs(AbsoluteAxisCode::ABS_HAT0X, 1),
            abs(AbsoluteAxisCode::ABS_HAT0Y, -1),
            abs(AbsoluteAxisCode::ABS_RZ, 200),
            abs(AbsoluteAxisCode::ABS_X, 32767),
            abs(AbsoluteAxisCode::ABS_Y, 1000),
        ] {
            pad.apply(&event);
        }
        let report = pad.report();
        assert_eq!(report[2], 1 << 4 | 1 << 3 | 1 << 0);
        assert_eq!(report[3], 1 << 4 | 1 << 2);
        assert_eq!(report[5], 200);
        assert_eq!(i16::from_le_bytes([report[6], report[7]]), 32767);
        // xpad reports ABS_Y as the bitwise complement of the raw value.
        assert_eq!(!i16::from_le_bytes([report[8], report[9]]), 1000);

        pad.apply(&key(KeyCode::BTN_SOUTH, 0));
        assert_eq!(pad.report()[3], 1 << 2);
    }
}
