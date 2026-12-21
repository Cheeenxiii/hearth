//! The virtual gamepad: a wired Xbox 360 controller as the xpad driver
//! presents it.

use std::io;

use evdev::{
    AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, InputId, KeyCode, UinputAbsSetup,
    uinput::VirtualDevice,
};

const NAME: &str = "Microsoft X-Box 360 pad";
const VENDOR: u16 = 0x045e;
const PRODUCT: u16 = 0x028e;
const VERSION: u16 = 0x0114;

pub const BUTTONS: [KeyCode; 11] = [
    KeyCode::BTN_SOUTH,
    KeyCode::BTN_EAST,
    KeyCode::BTN_NORTH,
    KeyCode::BTN_WEST,
    KeyCode::BTN_TL,
    KeyCode::BTN_TR,
    KeyCode::BTN_SELECT,
    KeyCode::BTN_START,
    KeyCode::BTN_MODE,
    KeyCode::BTN_THUMBL,
    KeyCode::BTN_THUMBR,
];

/// Each axis with its range, fuzz and flat, as xpad sets them.
pub const AXES: [(AbsoluteAxisCode, i32, i32, i32, i32); 8] = [
    (AbsoluteAxisCode::ABS_X, -32768, 32767, 16, 128),
    (AbsoluteAxisCode::ABS_Y, -32768, 32767, 16, 128),
    (AbsoluteAxisCode::ABS_RX, -32768, 32767, 16, 128),
    (AbsoluteAxisCode::ABS_RY, -32768, 32767, 16, 128),
    (AbsoluteAxisCode::ABS_Z, 0, 255, 0, 0),
    (AbsoluteAxisCode::ABS_RZ, 0, 255, 0, 0),
    (AbsoluteAxisCode::ABS_HAT0X, -1, 1, 0, 0),
    (AbsoluteAxisCode::ABS_HAT0Y, -1, 1, 0, 0),
];

/// The range of `axis`, if the gamepad has it.
pub fn axis_range(axis: AbsoluteAxisCode) -> Option<(i32, i32)> {
    AXES.iter()
        .find(|(code, ..)| *code == axis)
        .map(|&(_, min, max, ..)| (min, max))
}

pub fn create() -> io::Result<VirtualDevice> {
    let buttons: AttributeSet<KeyCode> = BUTTONS.iter().copied().collect();
    let mut builder = VirtualDevice::builder()?
        .name(NAME)
        .input_id(InputId::new(BusType::BUS_USB, VENDOR, PRODUCT, VERSION))
        .with_keys(&buttons)?;
    for (axis, min, max, fuzz, flat) in AXES {
        let info = AbsInfo::new(0, min, max, fuzz, flat, 0);
        builder = builder.with_absolute_axis(&UinputAbsSetup::new(axis, info))?;
    }
    builder.build()
}
