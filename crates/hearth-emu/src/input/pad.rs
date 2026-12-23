//! Translation of evdev gamepad events into RetroPad state.

use evdev::{AbsInfo, AbsoluteAxisCode, AttributeSetRef, EventType, InputEvent, KeyCode};

use super::layout::{Layout, Position, Side, id};

/// Trigger travel, in thousandths of the axis range, at which a trigger counts
/// as pressed, and below which it counts as released again.
const TRIGGER_PRESS: i64 = 300;
const TRIGGER_RELEASE: i64 = 200;

/// How far a stick is pushed, in thousandths of its travel, when it
/// starts to move the D-pad, and below which it lets go.
const STICK_PRESS: i64 = 500;
const STICK_RELEASE: i64 = 400;

/// The D-pad directions, as a mask of RetroPad buttons.
const DPAD: u16 = 1 << id::UP | 1 << id::DOWN | 1 << id::LEFT | 1 << id::RIGHT;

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

/// USB vendor id of Sony.
const SONY: u16 = 0x054c;

/// Which of the left and top face buttons `BTN_WEST` and `BTN_NORTH` are. The
/// kernel's gamepad specification says it in their names, but its xpad driver
/// and most others give the codes to the X and Y of an Xbox controller, which
/// are at the left and at the top.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FaceCodes {
    /// `BTN_NORTH` is the left button and `BTN_WEST` the top one.
    #[default]
    Xbox,
    /// The codes are those of the positions.
    Positions,
}

impl FaceCodes {
    /// The codes of the drivers for the gamepads of `vendor`. Only Sony's
    /// follow the specification among those InputPlumber's virtual gamepads
    /// get; SDL tells them apart the same way.
    pub fn of_vendor(vendor: u16) -> FaceCodes {
        if vendor == SONY {
            FaceCodes::Positions
        } else {
            FaceCodes::Xbox
        }
    }
}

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
    /// The controls held, whatever they press in the game, each as the
    /// RetroPad button of its position.
    pub held: u16,
    /// Left analog stick.
    pub left: Stick,
    /// Right analog stick.
    pub right: Stick,
}

impl Pad {
    /// Whether the button at `position` is held.
    pub fn holds(&self, position: Position) -> bool {
        self.held & position.mask() != 0
    }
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
    face_codes: FaceCodes,
    layout: Layout,
    pad: Pad,
    /// The D-pad directions the stick that moves it is pushed towards.
    stick: u16,
    ranges: Ranges,
    l2: bool,
    r2: bool,
}

impl Mapper {
    /// Builds the state from a snapshot of the kernel's view of a device: the
    /// pressed keys and every absolute axis with its range and current value.
    pub fn from_snapshot(
        face_codes: FaceCodes,
        layout: Layout,
        keys: &AttributeSetRef<KeyCode>,
        axes: &[(AbsoluteAxisCode, AbsInfo)],
    ) -> Self {
        let mut mapper = Self {
            face_codes,
            layout,
            ..Self::default()
        };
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
            self.pad.held |= mask;
        } else {
            self.pad.held &= !mask;
        }
        self.update_buttons();
    }

    /// The D-pad wins over the stick, so that a game never sees two opposite
    /// directions, which no original controller could send.
    fn update_buttons(&mut self) {
        let stick = if self.pad.held & DPAD == 0 {
            self.stick
        } else {
            0
        };
        self.pad.buttons = self.layout.buttons(self.pad.held) | stick;
    }

    /// Follows a stick with the D-pad directions, when the layout asks for it.
    fn move_dpad(&mut self) {
        let stick = match self.layout.dpad_stick {
            Some(Side::Left) => self.pad.left,
            Some(Side::Right) => self.pad.right,
            None => return,
        };
        self.stick = directions(stick, self.stick != 0);
        self.update_buttons();
    }

    fn key(&mut self, key: KeyCode, pressed: bool) {
        let (left, top) = match self.face_codes {
            FaceCodes::Xbox => (KeyCode::BTN_NORTH, KeyCode::BTN_WEST),
            FaceCodes::Positions => (KeyCode::BTN_WEST, KeyCode::BTN_NORTH),
        };
        let button = match key {
            KeyCode::BTN_SOUTH => id::B,
            KeyCode::BTN_EAST => id::A,
            key if key == left => id::Y,
            key if key == top => id::X,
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
                self.move_dpad();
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

/// The one or two D-pad directions nearest to where `stick` is pushed, none
/// near its centre. `pushed` is whether it was away from the centre before.
fn directions(stick: Stick, pushed: bool) -> u16 {
    let (x, y) = (i64::from(stick.x), i64::from(stick.y));
    let threshold = if pushed { STICK_RELEASE } else { STICK_PRESS } * i64::from(i16::MAX) / 1000;
    if x * x + y * y < threshold * threshold {
        return 0;
    }
    // Each of the eight directions covers 45 degrees: an axis counts unless
    // the stick is within 22.5 degrees of the other one (tangent 0.414).
    let counts = |axis: i64, other: i64| axis.abs() * 1000 > other.abs() * 414;
    let mut directions = 0;
    if counts(x, y) {
        directions |= 1 << if x < 0 { id::LEFT } else { id::RIGHT };
    }
    if counts(y, x) {
        directions |= 1 << if y < 0 { id::UP } else { id::DOWN };
    }
    directions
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
        mapper_with(Layout::default(), axes)
    }

    fn mapper_with(layout: Layout, axes: &[(AbsoluteAxisCode, (i32, i32))]) -> Mapper {
        let axes: Vec<_> = axes
            .iter()
            .map(|(axis, range)| (*axis, info(0, *range)))
            .collect();
        Mapper::from_snapshot(FaceCodes::default(), layout, &AttributeSet::new(), &axes)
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
            (KeyCode::BTN_NORTH, id::Y),
            (KeyCode::BTN_WEST, id::X),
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
    fn a_sony_gamepad_names_the_left_and_top_buttons_by_position() {
        let mapped = |vendor, code| {
            let keys = AttributeSet::from_iter([code]);
            let face_codes = FaceCodes::of_vendor(vendor);
            Mapper::from_snapshot(face_codes, Layout::default(), &keys, &[])
                .pad()
                .buttons
        };
        assert_eq!(mapped(0x054c, KeyCode::BTN_WEST), 1 << id::Y);
        assert_eq!(mapped(0x054c, KeyCode::BTN_NORTH), 1 << id::X);
        assert_eq!(mapped(0x045e, KeyCode::BTN_WEST), 1 << id::X);
        assert_eq!(mapped(0x045e, KeyCode::BTN_NORTH), 1 << id::Y);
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
        let mapper = Mapper::from_snapshot(FaceCodes::default(), Layout::default(), &keys, &axes);
        assert_eq!(
            mapper.pad().buttons,
            1 << id::B | 1 << id::R2 | 1 << id::RIGHT
        );
        assert_eq!(mapper.pad().left, Stick { x: i16::MAX, y: 0 });
    }

    /// A pad whose left stick moves the D-pad.
    fn stick_mapper() -> Mapper {
        mapper_with(
            Layout::new(&[], Some(Side::Left)),
            &[
                (AbsoluteAxisCode::ABS_X, SIGNED),
                (AbsoluteAxisCode::ABS_Y, SIGNED),
            ],
        )
    }

    fn push(mapper: &mut Mapper, x: i32, y: i32) {
        mapper.apply(abs(AbsoluteAxisCode::ABS_X, x));
        mapper.apply(abs(AbsoluteAxisCode::ABS_Y, y));
    }

    #[test]
    fn the_left_stick_moves_the_dpad_in_eight_directions() {
        let (up, down) = (1 << id::UP, 1 << id::DOWN);
        let (left, right) = (1 << id::LEFT, 1 << id::RIGHT);
        for (x, y, expected) in [
            (0, 0, 0),
            (30000, 0, right),
            (-30000, 0, left),
            (0, -30000, up),
            (0, 30000, down),
            (22000, -22000, up | right),
            (-22000, 22000, down | left),
            (30000, 10000, right),
            (28000, 14000, right | down),
        ] {
            let mut mapper = stick_mapper();
            push(&mut mapper, x, y);
            assert_eq!(mapper.pad().buttons, expected, "({x}, {y})");
        }
    }

    #[test]
    fn the_left_stick_moves_the_dpad_with_hysteresis() {
        let right = 1 << id::RIGHT;
        let mut mapper = stick_mapper();
        for (x, expected) in [
            (15000, 0),
            (17000, right),
            (15000, right),
            (12000, 0),
            (15000, 0),
        ] {
            push(&mut mapper, x, 0);
            assert_eq!(mapper.pad().buttons, expected, "{x}");
        }
    }

    #[test]
    fn the_dpad_wins_over_the_left_stick() {
        let mut mapper = stick_mapper();
        push(&mut mapper, 30000, 0);
        mapper.apply(abs(AbsoluteAxisCode::ABS_HAT0X, -1));
        assert_eq!(mapper.pad().buttons, 1 << id::LEFT);
        mapper.apply(abs(AbsoluteAxisCode::ABS_HAT0X, 0));
        assert_eq!(mapper.pad().buttons, 1 << id::RIGHT);
    }

    #[test]
    fn the_right_stick_moves_the_dpad_when_the_layout_says_so() {
        let mut mapper = mapper_with(
            Layout::new(&[], Some(Side::Right)),
            &[
                (AbsoluteAxisCode::ABS_X, SIGNED),
                (AbsoluteAxisCode::ABS_RY, SIGNED),
            ],
        );
        mapper.apply(abs(AbsoluteAxisCode::ABS_X, 30000));
        assert_eq!(mapper.pad().buttons, 0);
        mapper.apply(abs(AbsoluteAxisCode::ABS_RY, -30000));
        assert_eq!(mapper.pad().buttons, 1 << id::UP);
    }

    #[test]
    fn the_left_stick_leaves_the_dpad_alone_by_default() {
        let mut mapper = mapper(&[(AbsoluteAxisCode::ABS_X, SIGNED)]);
        mapper.apply(abs(AbsoluteAxisCode::ABS_X, 32767));
        assert_eq!(mapper.pad().buttons, 0);
    }

    #[test]
    fn the_layout_applies_to_buttons_and_not_to_the_state_they_keep() -> Result<(), String> {
        let layout = Layout::new(&["south=a".parse()?, "west=b".parse()?], None);
        let mut mapper = mapper_with(layout, &[]);
        mapper.apply(key(KeyCode::BTN_SOUTH, 1));
        mapper.apply(key(KeyCode::BTN_EAST, 1));
        assert_eq!(mapper.pad().buttons, 1 << id::A);
        mapper.apply(key(KeyCode::BTN_SOUTH, 0));
        assert_eq!(mapper.pad().buttons, 1 << id::A, "east still holds it");
        mapper.apply(key(KeyCode::BTN_EAST, 0));
        mapper.apply(key(KeyCode::BTN_NORTH, 1));
        assert_eq!(mapper.pad().buttons, 1 << id::B);
        Ok(())
    }
}
