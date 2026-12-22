//! Decoder of the reports of InputPlumber's debug target (ADR 0023).
//!
//! The target (`org.shadowblip.Input.Debug`) publishes the capability report of
//! its composite device in the `InputCapabilityReport` property and every change
//! of state in `InputReport(ay)` signals. Both follow InputPlumber's unified
//! gamepad format, as of 0.86.1:
//!
//! - A capability report is a 4-byte header (major version, minor version,
//!   report type `0x01`, capability count) followed by 5 bytes per capability:
//!   the capability id (u16), the value type (u8) and the bit offset of the
//!   value in the data of a report (u16), integers little-endian.
//! - A data report is 68 bytes: major version, minor version, report type
//!   `0x02`, a byte of padding, a u16 state counter, then 62 bytes of data.
//!   Bits of a byte are numbered from the least significant one. A value that
//!   is not a bool starts at the byte holding its offset.

use std::error::Error;
use std::fmt;

/// A button, in the positions of the Linux gamepad specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    South,
    East,
    North,
    West,
    L1,
    R1,
    L3,
    R3,
    Select,
    Start,
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
}

/// An analog axis.
///
/// Sticks follow evdev: `-1.0` is left or up, `1.0` is right or down, and the
/// stick at rest reads `0.0`. Triggers range from `0.0` released to `1.0` fully
/// pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    L2,
    R2,
}

/// A change of state of the controller.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RawEvent {
    Button { button: Button, pressed: bool },
    Axis { axis: Axis, value: f64 },
}

/// Why a capability report was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawError {
    /// The report ends before its header or its last capability.
    Truncated,
    /// The report is not a capability report; the byte is its report type.
    NotCapabilityReport(u8),
    /// The major version of the format is not the one decoded here.
    UnsupportedVersion(u8),
    /// A capability this decoder reads has another value type than the format
    /// gives it.
    UnexpectedValueType { capability: u16, value_type: u8 },
    /// The value of a capability lies outside the data of a report.
    OffsetOutOfRange { capability: u16, offset: u16 },
}

impl fmt::Display for RawError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RawError::Truncated => write!(f, "capability report is truncated"),
            RawError::NotCapabilityReport(kind) => {
                write!(f, "report type {kind:#04x} is not a capability report")
            }
            RawError::UnsupportedVersion(major) => {
                write!(f, "unsupported report format version {major}")
            }
            RawError::UnexpectedValueType {
                capability,
                value_type,
            } => {
                write!(
                    f,
                    "capability {capability:#06x} has unexpected value type {value_type:#04x}"
                )
            }
            RawError::OffsetOutOfRange { capability, offset } => {
                write!(
                    f,
                    "capability {capability:#06x} at bit {offset} lies outside the report"
                )
            }
        }
    }
}

impl Error for RawError {}

const SPEC_MAJOR: u8 = 1;
const CAPABILITY_REPORT_TYPE: u8 = 0x01;
const DATA_REPORT_TYPE: u8 = 0x02;
const CAPABILITY_LEN: usize = 5;
/// Bytes before the data in a data report.
const DATA_START: usize = 6;
/// Bytes of data in a data report.
const DATA_LEN: usize = 62;

const VALUE_BOOL: u8 = 0x01;
const VALUE_UINT8: u8 = 0x02;
const VALUE_UINT16_VECTOR2: u8 = 0x13;

/// What InputPlumber encodes a stick at rest as, `(0.0 + 1.0) / 2.0 * 65535`
/// truncated.
const STICK_CENTER: u16 = 32767;

/// Where the state of one capability lives in the data and what it last was.
#[derive(Debug, Clone)]
struct Input {
    byte: usize,
    bit: u8,
    state: State,
}

#[derive(Debug, Clone)]
enum State {
    Button { button: Button, pressed: bool },
    Stick { x: Axis, y: Axis, raw: [u16; 2] },
    Trigger { axis: Axis, raw: u8 },
}

impl State {
    /// The state of the capability `id` at rest and the value type it has.
    fn at_rest(id: u16) -> Option<(State, u8)> {
        let button = |button| {
            Some((
                State::Button {
                    button,
                    pressed: false,
                },
                VALUE_BOOL,
            ))
        };
        let stick = |x, y| {
            Some((
                State::Stick {
                    x,
                    y,
                    raw: [STICK_CENTER; 2],
                },
                VALUE_UINT16_VECTOR2,
            ))
        };
        let trigger = |axis| Some((State::Trigger { axis, raw: 0 }, VALUE_UINT8));
        match id {
            0x130 => button(Button::South),
            0x131 => button(Button::East),
            // InputPlumber names these two by the Xbox marks, X then Y.
            0x133 => button(Button::West),
            0x134 => button(Button::North),
            0x136 => button(Button::L1),
            0x137 => button(Button::R1),
            0x13a => button(Button::Select),
            0x13b => button(Button::Start),
            0x13d => button(Button::L3),
            0x13e => button(Button::R3),
            0x220 => button(Button::DpadUp),
            0x221 => button(Button::DpadDown),
            0x222 => button(Button::DpadLeft),
            0x223 => button(Button::DpadRight),
            0x400 => stick(Axis::LeftX, Axis::LeftY),
            0x401 => stick(Axis::RightX, Axis::RightY),
            0x500 => trigger(Axis::L2),
            0x501 => trigger(Axis::R2),
            _ => None,
        }
    }

    /// The changes from this state to the state at rest.
    fn into_rest(self) -> Vec<RawEvent> {
        match self {
            State::Button { button, pressed } => pressed
                .then_some(RawEvent::Button {
                    button,
                    pressed: false,
                })
                .into_iter()
                .collect(),
            State::Stick { x, y, raw } => [x, y]
                .into_iter()
                .zip(raw)
                .filter(|&(_, raw)| raw != STICK_CENTER)
                .map(|(axis, _)| RawEvent::Axis { axis, value: 0.0 })
                .collect(),
            State::Trigger { axis, raw } => (raw != 0)
                .then_some(RawEvent::Axis { axis, value: 0.0 })
                .into_iter()
                .collect(),
        }
    }

    /// Bytes the value takes in the data.
    fn len(&self) -> usize {
        match self {
            State::Button { .. } | State::Trigger { .. } => 1,
            State::Stick { .. } => 4,
        }
    }
}

/// Decodes the data reports of one debug target.
#[derive(Debug, Clone)]
pub struct RawDecoder {
    inputs: Vec<Input>,
    /// Length of the shortest report that holds every input.
    min_len: usize,
}

impl RawDecoder {
    /// Reads the value of the target's `InputCapabilityReport` property.
    /// Capabilities that have no [`Button`] or [`Axis`] are ignored. The
    /// decoder starts with every input at rest.
    pub fn new(capabilities: &[u8]) -> Result<RawDecoder, RawError> {
        let [major, _minor, kind, count, body @ ..] = capabilities else {
            return Err(RawError::Truncated);
        };
        if *kind != CAPABILITY_REPORT_TYPE {
            return Err(RawError::NotCapabilityReport(*kind));
        }
        if *major != SPEC_MAJOR {
            return Err(RawError::UnsupportedVersion(*major));
        }
        let body = body
            .get(..usize::from(*count) * CAPABILITY_LEN)
            .ok_or(RawError::Truncated)?;

        let mut inputs = Vec::new();
        for entry in body.chunks_exact(CAPABILITY_LEN) {
            let &[id_lo, id_hi, value_type, offset_lo, offset_hi] = entry else {
                return Err(RawError::Truncated);
            };
            let id = u16::from_le_bytes([id_lo, id_hi]);
            let offset = u16::from_le_bytes([offset_lo, offset_hi]);
            let Some((state, expected)) = State::at_rest(id) else {
                continue;
            };
            if value_type != expected {
                return Err(RawError::UnexpectedValueType {
                    capability: id,
                    value_type,
                });
            }
            let byte = usize::from(offset / 8);
            if byte + state.len() > DATA_LEN {
                return Err(RawError::OffsetOutOfRange {
                    capability: id,
                    offset,
                });
            }
            inputs.push(Input {
                byte,
                bit: (offset % 8) as u8,
                state,
            });
        }

        let min_len = inputs
            .iter()
            .map(|input| DATA_START + input.byte + input.state.len())
            .max()
            .unwrap_or(DATA_START);
        Ok(RawDecoder { inputs, min_len })
    }

    /// Whether the decoder follows no input: the target's capability report
    /// is still the empty header InputPlumber starts it with, or lists only
    /// capabilities that have no [`Button`] or [`Axis`].
    pub fn is_empty(&self) -> bool {
        self.inputs.is_empty()
    }

    /// Decodes a payload of the target's `InputReport` signal and returns what
    /// changed since the previous report. A report that is too short, or is not
    /// a data report, changes nothing.
    pub fn decode(&mut self, report: &[u8]) -> Vec<RawEvent> {
        if report.len() < self.min_len || report.get(2) != Some(&DATA_REPORT_TYPE) {
            return Vec::new();
        }
        let Some(data) = report.get(DATA_START..) else {
            return Vec::new();
        };
        let mut events = Vec::new();
        for input in &mut self.inputs {
            input.update(data, &mut events);
        }
        events
    }

    /// The changes that bring every input back to rest, for a target that is
    /// gone: the one that replaces it starts at rest and reports no release
    /// of what was held on the first.
    pub fn into_rest(self) -> Vec<RawEvent> {
        self.inputs
            .into_iter()
            .flat_map(|input| input.state.into_rest())
            .collect()
    }
}

impl Input {
    fn update(&mut self, data: &[u8], events: &mut Vec<RawEvent>) {
        match &mut self.state {
            State::Button { button, pressed } => {
                let Some(byte) = data.get(self.byte) else {
                    return;
                };
                let now = byte & (1 << self.bit) != 0;
                if now != *pressed {
                    *pressed = now;
                    events.push(RawEvent::Button {
                        button: *button,
                        pressed: now,
                    });
                }
            }
            State::Stick { x, y, raw } => {
                let Some(bytes) = data.get(self.byte..self.byte + 4) else {
                    return;
                };
                let now = [
                    u16::from_le_bytes([bytes[0], bytes[1]]),
                    u16::from_le_bytes([bytes[2], bytes[3]]),
                ];
                for ((axis, was), is) in [*x, *y].into_iter().zip(raw.iter_mut()).zip(now) {
                    if is != *was {
                        *was = is;
                        events.push(RawEvent::Axis {
                            axis,
                            value: stick_value(is),
                        });
                    }
                }
            }
            State::Trigger { axis, raw } => {
                let Some(&now) = data.get(self.byte) else {
                    return;
                };
                if now != *raw {
                    *raw = now;
                    events.push(RawEvent::Axis {
                        axis: *axis,
                        value: f64::from(now) / 255.0,
                    });
                }
            }
        }
    }
}

/// Inverse of InputPlumber's `(value + 1.0) / 2.0 * 65535`, with the rest
/// position it writes mapped to exactly `0.0`.
fn stick_value(raw: u16) -> f64 {
    let offset = f64::from(raw) - f64::from(STICK_CENTER);
    if raw >= STICK_CENTER {
        offset / f64::from(u16::MAX - STICK_CENTER)
    } else {
        offset / f64::from(STICK_CENTER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u16 = 0x13b;
    const SOUTH: u16 = 0x130;
    const GUIDE: u16 = 0x13c;
    const LEFT_STICK: u16 = 0x400;
    const RIGHT_STICK: u16 = 0x401;
    const LEFT_TRIGGER: u16 = 0x500;
    const RIGHT_TRIGGER: u16 = 0x501;

    fn capability_report(entries: &[(u16, u8, u16)]) -> Vec<u8> {
        let mut report = vec![1, 0, CAPABILITY_REPORT_TYPE, entries.len() as u8];
        for (id, value_type, offset) in entries {
            report.extend(id.to_le_bytes());
            report.push(*value_type);
            report.extend(offset.to_le_bytes());
        }
        report
    }

    /// Both sticks, both triggers and three buttons, in the order InputPlumber
    /// lays them out: vectors, then bytes, then bits.
    fn gamepad_capabilities() -> Vec<u8> {
        capability_report(&[
            (LEFT_STICK, VALUE_UINT16_VECTOR2, 0),
            (RIGHT_STICK, VALUE_UINT16_VECTOR2, 32),
            (LEFT_TRIGGER, VALUE_UINT8, 64),
            (RIGHT_TRIGGER, VALUE_UINT8, 72),
            (SOUTH, VALUE_BOOL, 80),
            (GUIDE, VALUE_BOOL, 81),
            (START, VALUE_BOOL, 82),
        ])
    }

    fn data_report(edit: impl FnOnce(&mut [u8])) -> Vec<u8> {
        let mut report = vec![0; DATA_START + DATA_LEN];
        report[..3].copy_from_slice(&[1, 0, DATA_REPORT_TYPE]);
        edit(&mut report[DATA_START..]);
        report
    }

    fn decoder(capabilities: &[u8]) -> RawDecoder {
        match RawDecoder::new(capabilities) {
            Ok(decoder) => decoder,
            Err(error) => panic!("capability report refused: {error}"),
        }
    }

    fn at_rest() -> Vec<u8> {
        data_report(|data| {
            data[..2].copy_from_slice(&STICK_CENTER.to_le_bytes());
            data[2..4].copy_from_slice(&STICK_CENTER.to_le_bytes());
            data[4..6].copy_from_slice(&STICK_CENTER.to_le_bytes());
            data[6..8].copy_from_slice(&STICK_CENTER.to_le_bytes());
        })
    }

    #[test]
    fn a_target_that_goes_brings_only_what_is_held_back_to_rest() {
        let mut decoder = decoder(&gamepad_capabilities());
        decoder.decode(&at_rest());
        assert_eq!(decoder.clone().into_rest(), []);

        let mut held = at_rest();
        held[DATA_START + 2..DATA_START + 4].copy_from_slice(&u16::MAX.to_le_bytes());
        held[DATA_START + 8] = 255;
        held[DATA_START + 10] = 0b001;
        decoder.decode(&held);
        assert_eq!(
            decoder.into_rest(),
            [
                RawEvent::Axis {
                    axis: Axis::LeftY,
                    value: 0.0
                },
                RawEvent::Axis {
                    axis: Axis::L2,
                    value: 0.0
                },
                RawEvent::Button {
                    button: Button::South,
                    pressed: false
                },
            ]
        );
    }

    #[test]
    fn reads_the_layout_of_inputplumbers_own_report_test() {
        // `test_packing` in input_capability_report_test.rs: Start, then Select.
        let packed = [
            1, 0, 1, 2, //
            0x3b, 0x01, 0x01, 0, 0, //
            0x3a, 0x01, 0x01, 1, 0,
        ];
        let mut decoder = decoder(&packed);

        assert_eq!(
            decoder.decode(&data_report(|data| data[0] = 0b01)),
            [RawEvent::Button {
                button: Button::Start,
                pressed: true
            }]
        );
        assert_eq!(
            decoder.decode(&data_report(|data| data[0] = 0b11)),
            [RawEvent::Button {
                button: Button::Select,
                pressed: true
            }]
        );
    }

    #[test]
    fn reports_press_and_release_once() {
        let mut decoder = decoder(&gamepad_capabilities());
        let mut pressed = at_rest();
        pressed[DATA_START + 10] = 0b001;

        assert_eq!(
            decoder.decode(&pressed),
            [RawEvent::Button {
                button: Button::South,
                pressed: true
            }]
        );
        assert!(decoder.decode(&pressed).is_empty());
        assert_eq!(
            decoder.decode(&at_rest()),
            [RawEvent::Button {
                button: Button::South,
                pressed: false
            }]
        );
    }

    #[test]
    fn a_zeroed_stick_reads_fully_left_and_up() {
        // InputPlumber starts from a zeroed report, so sticks it has not heard
        // from yet read as the minimum.
        let mut decoder = decoder(&gamepad_capabilities());

        assert_eq!(
            decoder.decode(&data_report(|_| ())),
            [
                RawEvent::Axis {
                    axis: Axis::LeftX,
                    value: -1.0
                },
                RawEvent::Axis {
                    axis: Axis::LeftY,
                    value: -1.0
                },
                RawEvent::Axis {
                    axis: Axis::RightX,
                    value: -1.0
                },
                RawEvent::Axis {
                    axis: Axis::RightY,
                    value: -1.0
                },
            ]
        );
    }

    #[test]
    fn reads_each_bit_of_a_byte() {
        let mut decoder = decoder(&gamepad_capabilities());
        let mut report = at_rest();
        report[DATA_START + 10] = 0b100;

        assert_eq!(
            decoder.decode(&report),
            [RawEvent::Button {
                button: Button::Start,
                pressed: true
            }]
        );
    }

    #[test]
    fn a_report_without_inputs_is_empty() {
        assert!(decoder(&capability_report(&[])).is_empty());
        assert!(decoder(&capability_report(&[(GUIDE, VALUE_BOOL, 81)])).is_empty());
        assert!(!decoder(&gamepad_capabilities()).is_empty());
    }

    #[test]
    fn ignores_capabilities_without_a_variant() {
        let mut decoder = decoder(&gamepad_capabilities());
        let mut report = at_rest();
        report[DATA_START + 10] = 0b010;

        assert!(decoder.decode(&report).is_empty());
    }

    #[test]
    fn normalises_sticks_to_evdev_directions() {
        let mut decoder = decoder(&gamepad_capabilities());
        let mut report = at_rest();
        report[DATA_START..DATA_START + 2].copy_from_slice(&u16::MAX.to_le_bytes());
        report[DATA_START + 2..DATA_START + 4].copy_from_slice(&u16::MAX.to_le_bytes());
        report[DATA_START + 4..DATA_START + 6].copy_from_slice(&0u16.to_le_bytes());

        assert_eq!(
            decoder.decode(&report),
            [
                RawEvent::Axis {
                    axis: Axis::LeftX,
                    value: 1.0
                },
                RawEvent::Axis {
                    axis: Axis::LeftY,
                    value: 1.0
                },
                RawEvent::Axis {
                    axis: Axis::RightX,
                    value: -1.0
                },
            ]
        );
    }

    #[test]
    fn reports_only_the_axis_that_moved() {
        let mut decoder = decoder(&gamepad_capabilities());
        let mut report = at_rest();
        report[DATA_START + 2..DATA_START + 4].copy_from_slice(&49151u16.to_le_bytes());

        let events = decoder.decode(&report);
        let [
            RawEvent::Axis {
                axis: Axis::LeftY,
                value,
            },
        ] = events[..]
        else {
            panic!("unexpected events {events:?}");
        };
        assert!((value - 0.5).abs() < 1e-4);
    }

    #[test]
    fn normalises_triggers_to_the_unit_range() {
        let mut decoder = decoder(&gamepad_capabilities());
        let mut report = at_rest();
        report[DATA_START + 8] = 255;
        report[DATA_START + 9] = 51;

        assert_eq!(
            decoder.decode(&report),
            [
                RawEvent::Axis {
                    axis: Axis::L2,
                    value: 1.0
                },
                RawEvent::Axis {
                    axis: Axis::R2,
                    value: 0.2
                },
            ]
        );
    }

    #[test]
    fn reports_nothing_when_the_state_is_unchanged() {
        let mut decoder = decoder(&gamepad_capabilities());

        assert!(decoder.decode(&at_rest()).is_empty());
        assert!(decoder.decode(&at_rest()).is_empty());
    }

    #[test]
    fn a_state_counter_alone_changes_nothing() {
        let mut decoder = decoder(&gamepad_capabilities());
        let mut report = at_rest();
        report[4..6].copy_from_slice(&7u16.to_le_bytes());

        assert!(decoder.decode(&report).is_empty());
    }

    #[test]
    fn short_and_foreign_reports_change_nothing() {
        let mut decoder = decoder(&gamepad_capabilities());
        let mut report = at_rest();
        report[DATA_START + 10] = 0b001;

        assert!(decoder.decode(&[]).is_empty());
        assert!(decoder.decode(&report[..2]).is_empty());
        assert!(decoder.decode(&report[..DATA_START + 10]).is_empty());

        report[2] = CAPABILITY_REPORT_TYPE;
        assert!(decoder.decode(&report).is_empty());

        report[2] = DATA_REPORT_TYPE;
        assert_eq!(decoder.decode(&report).len(), 1);
    }

    fn refusal(capabilities: &[u8]) -> Option<RawError> {
        RawDecoder::new(capabilities).err()
    }

    #[test]
    fn refuses_malformed_capability_reports() {
        let good = gamepad_capabilities();
        assert_eq!(refusal(&good), None);

        assert_eq!(refusal(&[]), Some(RawError::Truncated));
        assert_eq!(refusal(&good[..good.len() - 1]), Some(RawError::Truncated));

        let mut other_type = good.clone();
        other_type[2] = DATA_REPORT_TYPE;
        assert_eq!(
            refusal(&other_type),
            Some(RawError::NotCapabilityReport(DATA_REPORT_TYPE))
        );

        let mut other_version = good;
        other_version[0] = 2;
        assert_eq!(
            refusal(&other_version),
            Some(RawError::UnsupportedVersion(2))
        );

        assert_eq!(
            refusal(&capability_report(&[(SOUTH, VALUE_UINT8, 0)])),
            Some(RawError::UnexpectedValueType {
                capability: SOUTH,
                value_type: VALUE_UINT8
            })
        );
        assert_eq!(
            refusal(&capability_report(&[(SOUTH, VALUE_BOOL, 8 * 62)])),
            Some(RawError::OffsetOutOfRange {
                capability: SOUTH,
                offset: 8 * 62
            })
        );
        assert_eq!(
            refusal(&capability_report(&[(
                LEFT_STICK,
                VALUE_UINT16_VECTOR2,
                8 * 60
            )])),
            Some(RawError::OffsetOutOfRange {
                capability: LEFT_STICK,
                offset: 8 * 60
            })
        );
    }

    #[test]
    fn stick_values_span_the_range_with_exact_centre() {
        assert_eq!(stick_value(0), -1.0);
        assert_eq!(stick_value(STICK_CENTER), 0.0);
        assert_eq!(stick_value(u16::MAX), 1.0);
    }
}
