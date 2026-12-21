//! The reports of the fake debug target.
//!
//! A capability report holds the number of buttons and of axes a report
//! carries. A report holds one byte per button, `1` while it is pressed, in
//! the order of the protocol's button enum, then one little-endian `i16` per
//! axis, in the order of its axis enum, `32767` being full deflection.
//!
//! This layout is the one `src/input/raw.rs` decodes; the fake InputPlumber
//! takes the bytes as they are.

use crate::client::{Axis, Button};

const BUTTONS: u8 = 14;
const AXES: u8 = 6;

/// The capability report of a gamepad that has every button and axis.
pub fn capabilities() -> Vec<u8> {
    vec![BUTTONS, AXES]
}

/// A report with `pressed` buttons held and the given axes deflected; every
/// other button and axis is at rest.
pub fn report(pressed: &[Button], axes: &[(Axis, f64)]) -> Vec<u8> {
    let mut report = vec![0; usize::from(BUTTONS)];
    for &button in pressed {
        report[button as usize] = 1;
    }
    let mut values = [0i16; AXES as usize];
    for &(axis, value) in axes {
        values[axis as usize] = (value * f64::from(i16::MAX)).round() as i16;
    }
    report.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    report
}
