//! Translation of evdev gamepad events into RetroPad state.

use evdev::{AbsInfo, AbsoluteAxisCode, AttributeSetRef, EventType, InputEvent, KeyCode};

/// RetroPad button ids: the bit positions of `RETRO_DEVICE_ID_JOYPAD_*`.
mod id {
    pub const B: u16 = 0;
    pub const Y: u16 = 1;
    pub const SELECT: u16 = 2;
    pub const START: u16 = 3;
    pub const UP: u16 = 4;
    pub const DOWN: u16 = 5;
    pub const LEFT: u16 = 6;
    pub const RIGHT: u16 = 7;
    pub const A: u16 = 8;
    pub const X: u16 = 9;
    pub const L: u16 = 10;
    pub const R: u16 = 11;
    pub const L2: u16 = 12;
    pub const R2: u16 = 13;
    pub const L3: u16 = 14;
    pub const R3: u16 = 15;
}

/// Trigger travel, in thousandths of the axis range, at which a trigger counts
/// as pressed, and below which it counts as released again.
const TRIGGER_PRESS: i64 = 300;
const TRIGGER_RELEASE: i64 = 200;

/// Buttons whose state is read from the kernel when a device is opened or
/// resynchronised.
const BUTTON_KEYS: [KeyCode; 10] = [
    KeyCode::BTN_SOUTH,
    KeyCode::BTN_EAST,
    KeyCode::BTN_WEST,
    KeyCode::BTN_NORTH,
    KeyCode::BTN_TL,
    KeyCode::BTN_TR,
    KeyCode::BTN_THUMBL,
    KeyCode::BTN_THUMBR,
    KeyCode::BTN_SELECT,
    KeyCode::BTN_START,
];

/// State of one analog stick in the libretro range, y positive downwards.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stick {
    /// Horizontal position, `-0x8000..=0x7fff`, right positive.
    pub x: i16,
    /// Vertical position, `-0x8000..=0x7fff`, down positive.
    pub y: i16,
}

/// State of one RetroPad.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pad {
    /// `RETRO_DEVICE_ID_JOYPAD` bitmask: bit `i` set means RetroPad id `i` is
    /// pressed (B=0, Y=1, SELECT=2, START=3, UP=4, DOWN=5, LEFT=6, RIGHT=7,
    /// A=8, X=9, L=10, R=11, L2=12, R2=13, L3=14, R3=15).
    pub buttons: u16,
    /// Left analog stick.
    pub left: Stick,
    /// Right analog stick.
    pub right: Stick,
}

/// The reported range of one absolute axis.
#[derive(Clone, Copy, Debug)]
struct Range {
    min: i32,
    max: i32,
}

impl Range {
    /// `None` for an axis that reports no usable range.
    fn new(min: i32, max: i32) -> Option<Self> {
        (max > min).then_some(Self { min, max })
    }

    /// Position of `value` in the range, in thousandths.
    fn permille(self, value: i32) -> i64 {
        let span = i64::from(self.max) - i64::from(self.min);
        (i64::from(value.clamp(self.min, self.max)) - i64::from(self.min)) * 1000 / span
    }

    /// Linear map of the range onto the libretro analog range.
    fn scale(self, value: i32) -> i16 {
        let span = i64::from(self.max) - i64::from(self.min);
        let offset = i64::from(value.clamp(self.min, self.max)) - i64::from(self.min);
        let scaled = (offset * 0xffff + span / 2) / span - 0x8000;
        scaled.clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16
    }
}

/// Ranges of the axes the mapping uses.
#[derive(Clone, Copy, Debug, Default)]
struct Ranges {
    x: Option<Range>,
    y: Option<Range>,
    rx: Option<Range>,
    ry: Option<Range>,
    z: Option<Range>,
    rz: Option<Range>,
}

impl Ranges {
    fn get(&self, axis: AbsoluteAxisCode) -> Option<Range> {
        match axis {
            AbsoluteAxisCode::ABS_X => self.x,
            AbsoluteAxisCode::ABS_Y => self.y,
            AbsoluteAxisCode::ABS_RX => self.rx,
            AbsoluteAxisCode::ABS_RY => self.ry,
            AbsoluteAxisCode::ABS_Z => self.z,
            AbsoluteAxisCode::ABS_RZ => self.rz,
            _ => None,
        }
    }

    fn set(&mut self, axis: AbsoluteAxisCode, range: Option<Range>) {
        match axis {
            AbsoluteAxisCode::ABS_X => self.x = range,
            AbsoluteAxisCode::ABS_Y => self.y = range,
            AbsoluteAxisCode::ABS_RX => self.rx = range,
            AbsoluteAxisCode::ABS_RY => self.ry = range,
            AbsoluteAxisCode::ABS_Z => self.z = range,
            AbsoluteAxisCode::ABS_RZ => self.rz = range,
            _ => {}
        }
    }
}

/// Folds the events of one gamepad into a [`Pad`].
#[derive(Clone, Debug, Default)]
pub struct Mapper {
    pad: Pad,
    ranges: Ranges,
    l2: bool,
    r2: bool,
}

impl Mapper {
    /// Builds the state from a snapshot of the kernel's view of a device: the
    /// pressed keys and every absolute axis with its range and current value.
    pub fn from_snapshot(
        keys: &AttributeSetRef<KeyCode>,
        axes: &[(AbsoluteAxisCode, AbsInfo)],
    ) -> Self {
        let mut mapper = Self::default();
        for (axis, info) in axes {
            mapper
                .ranges
                .set(*axis, Range::new(info.minimum(), info.maximum()));
        }
        for key in BUTTON_KEYS {
            if keys.contains(key) {
                mapper.key(key, true);
            }
        }
        for (axis, info) in axes {
            mapper.axis(*axis, info.value());
        }
        mapper
    }

    /// The current state.
    pub fn pad(&self) -> &Pad {
        &self.pad
    }

    /// Applies one event; events that are not gamepad input are ignored.
    pub fn apply(&mut self, event: InputEvent) {
        match event.event_type() {
            EventType::KEY => self.key(KeyCode::new(event.code()), event.value() != 0),
            EventType::ABSOLUTE => self.axis(AbsoluteAxisCode(event.code()), event.value()),
            _ => {}
        }
    }

    fn set_button(&mut self, button: u16, pressed: bool) {
        let mask = 1 << button;
        if pressed {
            self.pad.buttons |= mask;
        } else {
            self.pad.buttons &= !mask;
        }
    }

    fn key(&mut self, key: KeyCode, pressed: bool) {
        let button = match key {
            KeyCode::BTN_SOUTH => id::B,
            KeyCode::BTN_EAST => id::A,
            KeyCode::BTN_WEST => id::Y,
            KeyCode::BTN_NORTH => id::X,
            KeyCode::BTN_TL => id::L,
            KeyCode::BTN_TR => id::R,
            KeyCode::BTN_THUMBL => id::L3,
            KeyCode::BTN_THUMBR => id::R3,
            KeyCode::BTN_SELECT => id::SELECT,
            KeyCode::BTN_START => id::START,
            _ => return,
        };
        self.set_button(button, pressed);
    }

    fn axis(&mut self, axis: AbsoluteAxisCode, value: i32) {
        match axis {
            AbsoluteAxisCode::ABS_HAT0X => {
                self.set_button(id::LEFT, value < 0);
                self.set_button(id::RIGHT, value > 0);
            }
            AbsoluteAxisCode::ABS_HAT0Y => {
                self.set_button(id::UP, value < 0);
                self.set_button(id::DOWN, value > 0);
            }
            AbsoluteAxisCode::ABS_X
            | AbsoluteAxisCode::ABS_Y
            | AbsoluteAxisCode::ABS_RX
            | AbsoluteAxisCode::ABS_RY => {
                let Some(range) = self.ranges.get(axis) else {
                    return;
                };
                let scaled = range.scale(value);
                match axis {
                    AbsoluteAxisCode::ABS_X => self.pad.left.x = scaled,
                    AbsoluteAxisCode::ABS_Y => self.pad.left.y = scaled,
                    AbsoluteAxisCode::ABS_RX => self.pad.right.x = scaled,
                    _ => self.pad.right.y = scaled,
                }
            }
            AbsoluteAxisCode::ABS_Z | AbsoluteAxisCode::ABS_RZ => {
                let Some(range) = self.ranges.get(axis) else {
                    return;
                };
                let permille = range.permille(value);
                let (button, down) = if axis == AbsoluteAxisCode::ABS_Z {
                    (id::L2, &mut self.l2)
                } else {
                    (id::R2, &mut self.r2)
                };
                *down = if *down {
                    permille >= TRIGGER_RELEASE
                } else {
                    permille >= TRIGGER_PRESS
                };
                let pressed = *down;
                self.set_button(button, pressed);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use evdev::AttributeSet;

    use super::*;

    const SIGNED: (i32, i32) = (-32768, 32767);

    fn info(value: i32, (min, max): (i32, i32)) -> AbsInfo {
        AbsInfo::new(value, min, max, 0, 0, 0)
    }

    fn mapper(axes: &[(AbsoluteAxisCode, (i32, i32))]) -> Mapper {
        let axes: Vec<_> = axes
            .iter()
            .map(|(axis, range)| (*axis, info(0, *range)))
            .collect();
        Mapper::from_snapshot(&AttributeSet::new(), &axes)
    }

    fn key(code: KeyCode, value: i32) -> InputEvent {
        InputEvent::new(EventType::KEY.0, code.code(), value)
    }

    fn abs(code: AbsoluteAxisCode, value: i32) -> InputEvent {
        InputEvent::new(EventType::ABSOLUTE.0, code.0, value)
    }

    #[test]
    fn buttons_map_by_position() {
        let cases = [
            (KeyCode::BTN_SOUTH, id::B),
            (KeyCode::BTN_EAST, id::A),
            (KeyCode::BTN_WEST, id::Y),
            (KeyCode::BTN_NORTH, id::X),
            (KeyCode::BTN_TL, id::L),
            (KeyCode::BTN_TR, id::R),
            (KeyCode::BTN_THUMBL, id::L3),
            (KeyCode::BTN_THUMBR, id::R3),
            (KeyCode::BTN_SELECT, id::SELECT),
            (KeyCode::BTN_START, id::START),
        ];
        for (code, button) in cases {
            let mut mapper = Mapper::default();
            mapper.apply(key(code, 1));
            assert_eq!(mapper.pad().buttons, 1 << button, "{code:?}");
            mapper.apply(key(code, 2));
            assert_eq!(mapper.pad().buttons, 1 << button, "repeat {code:?}");
            mapper.apply(key(code, 0));
            assert_eq!(mapper.pad().buttons, 0, "release {code:?}");
        }
    }

    #[test]
    fn retropad_ids_match_libretro() {
        assert_eq!(
            [
                id::B,
                id::Y,
                id::SELECT,
                id::START,
                id::UP,
                id::DOWN,
                id::LEFT,
                id::RIGHT,
                id::A,
                id::X,
                id::L,
                id::R,
                id::L2,
                id::R2,
                id::L3,
                id::R3
            ],
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]
        );
    }

    #[test]
    fn unrelated_events_are_ignored() {
        let mut mapper = Mapper::default();
        mapper.apply(key(KeyCode::KEY_A, 1));
        mapper.apply(key(KeyCode::BTN_MODE, 1));
        mapper.apply(InputEvent::new(EventType::SYNCHRONIZATION.0, 0, 0));
        mapper.apply(abs(AbsoluteAxisCode::ABS_MT_SLOT, 3));
        assert_eq!(*mapper.pad(), Pad::default());
    }

    #[test]
    fn hat_drives_the_dpad() {
        let mut mapper = Mapper::default();
        mapper.apply(abs(AbsoluteAxisCode::ABS_HAT0X, -1));
        mapper.apply(abs(AbsoluteAxisCode::ABS_HAT0Y, -1));
        assert_eq!(mapper.pad().buttons, 1 << id::LEFT | 1 << id::UP);
        mapper.apply(abs(AbsoluteAxisCode::ABS_HAT0X, 1));
        mapper.apply(abs(AbsoluteAxisCode::ABS_HAT0Y, 1));
        assert_eq!(mapper.pad().buttons, 1 << id::RIGHT | 1 << id::DOWN);
        mapper.apply(abs(AbsoluteAxisCode::ABS_HAT0X, 0));
        mapper.apply(abs(AbsoluteAxisCode::ABS_HAT0Y, 0));
        assert_eq!(mapper.pad().buttons, 0);
    }

    #[test]
    fn sticks_scale_min_centre_max() {
        let mut mapper = mapper(&[
            (AbsoluteAxisCode::ABS_X, SIGNED),
            (AbsoluteAxisCode::ABS_Y, SIGNED),
            (AbsoluteAxisCode::ABS_RX, SIGNED),
            (AbsoluteAxisCode::ABS_RY, SIGNED),
        ]);
        mapper.apply(abs(AbsoluteAxisCode::ABS_X, -32768));
        mapper.apply(abs(AbsoluteAxisCode::ABS_Y, 32767));
        mapper.apply(abs(AbsoluteAxisCode::ABS_RX, 0));
        mapper.apply(abs(AbsoluteAxisCode::ABS_RY, 32767));
        assert_eq!(
            mapper.pad().left,
            Stick {
                x: i16::MIN,
                y: i16::MAX
            }
        );
        assert_eq!(mapper.pad().right, Stick { x: 0, y: i16::MAX });
    }

    #[test]
    fn sticks_scale_asymmetric_and_symmetric_ranges() {
        let mut mapper = mapper(&[
            (AbsoluteAxisCode::ABS_X, (0, 255)),
            (AbsoluteAxisCode::ABS_Y, (-1000, 1000)),
            (AbsoluteAxisCode::ABS_RX, (-100, 300)),
        ]);
        mapper.apply(abs(AbsoluteAxisCode::ABS_X, 0));
        assert_eq!(mapper.pad().left.x, i16::MIN);
        mapper.apply(abs(AbsoluteAxisCode::ABS_X, 255));
        assert_eq!(mapper.pad().left.x, i16::MAX);
        mapper.apply(abs(AbsoluteAxisCode::ABS_Y, -1000));
        assert_eq!(mapper.pad().left.y, i16::MIN);
        mapper.apply(abs(AbsoluteAxisCode::ABS_Y, 0));
        assert_eq!(mapper.pad().left.y, 0);
        mapper.apply(abs(AbsoluteAxisCode::ABS_Y, 1000));
        assert_eq!(mapper.pad().left.y, i16::MAX);
        mapper.apply(abs(AbsoluteAxisCode::ABS_RX, -100));
        assert_eq!(mapper.pad().right.x, i16::MIN);
        mapper.apply(abs(AbsoluteAxisCode::ABS_RX, 100));
        assert_eq!(mapper.pad().right.x, 0);
        mapper.apply(abs(AbsoluteAxisCode::ABS_RX, 300));
        assert_eq!(mapper.pad().right.x, i16::MAX);
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let mut mapper = mapper(&[(AbsoluteAxisCode::ABS_X, (-100, 100))]);
        mapper.apply(abs(AbsoluteAxisCode::ABS_X, 5000));
        assert_eq!(mapper.pad().left.x, i16::MAX);
        mapper.apply(abs(AbsoluteAxisCode::ABS_X, -5000));
        assert_eq!(mapper.pad().left.x, i16::MIN);
    }

    #[test]
    fn axes_without_a_usable_range_are_ignored() {
        let mut mapper = mapper(&[(AbsoluteAxisCode::ABS_X, (5, 5))]);
        mapper.apply(abs(AbsoluteAxisCode::ABS_X, 5));
        mapper.apply(abs(AbsoluteAxisCode::ABS_RX, 1000));
        mapper.apply(abs(AbsoluteAxisCode::ABS_Z, 1000));
        assert_eq!(*mapper.pad(), Pad::default());
    }

    #[test]
    fn triggers_press_with_hysteresis() {
        let mut mapper = mapper(&[
            (AbsoluteAxisCode::ABS_Z, (0, 1000)),
            (AbsoluteAxisCode::ABS_RZ, (0, 255)),
        ]);
        let l2 = 1 << id::L2;
        let r2 = 1 << id::R2;
        mapper.apply(abs(AbsoluteAxisCode::ABS_Z, 299));
        assert_eq!(mapper.pad().buttons, 0);
        mapper.apply(abs(AbsoluteAxisCode::ABS_Z, 300));
        assert_eq!(mapper.pad().buttons, l2);
        mapper.apply(abs(AbsoluteAxisCode::ABS_Z, 250));
        assert_eq!(mapper.pad().buttons, l2, "held inside the hysteresis band");
        mapper.apply(abs(AbsoluteAxisCode::ABS_Z, 199));
        assert_eq!(mapper.pad().buttons, 0);
        mapper.apply(abs(AbsoluteAxisCode::ABS_Z, 250));
        assert_eq!(mapper.pad().buttons, 0, "not pressed inside the band");

        mapper.apply(abs(AbsoluteAxisCode::ABS_RZ, 255));
        assert_eq!(mapper.pad().buttons, r2);
        mapper.apply(abs(AbsoluteAxisCode::ABS_RZ, 0));
        assert_eq!(mapper.pad().buttons, 0);
    }

    #[test]
    fn trigger_on_a_signed_range_uses_the_whole_range() {
        let mut mapper = mapper(&[(AbsoluteAxisCode::ABS_Z, SIGNED)]);
        mapper.apply(abs(AbsoluteAxisCode::ABS_Z, -32768));
        assert_eq!(mapper.pad().buttons, 0);
        mapper.apply(abs(AbsoluteAxisCode::ABS_Z, 32767));
        assert_eq!(mapper.pad().buttons, 1 << id::L2);
    }

    #[test]
    fn snapshot_restores_held_state() {
        let mut keys = AttributeSet::<KeyCode>::new();
        keys.insert(KeyCode::BTN_SOUTH);
        keys.insert(KeyCode::BTN_MODE);
        let axes = [
            (AbsoluteAxisCode::ABS_X, info(32767, SIGNED)),
            (AbsoluteAxisCode::ABS_Y, info(0, SIGNED)),
            (AbsoluteAxisCode::ABS_RZ, info(255, (0, 255))),
            (AbsoluteAxisCode::ABS_HAT0X, info(1, (-1, 1))),
        ];
        let mapper = Mapper::from_snapshot(&keys, &axes);
        assert_eq!(
            mapper.pad().buttons,
            1 << id::B | 1 << id::R2 | 1 << id::RIGHT
        );
        assert_eq!(mapper.pad().left, Stick { x: i16::MAX, y: 0 });
    }
}
