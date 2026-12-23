//! Listens to a virtual controller, made with uinput. Needs /dev/uinput and
//! udev: `cargo test --package hearth-controller --test listen -- --ignored`.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, EventType, InputEvent, InputId, KeyCode,
    UinputAbsSetup,
};
use hearth_controller::buttons::Button;
use hearth_controller::labels::Labels;
use hearth_controller::{Change, Heard, listen};

const TIMEOUT: Duration = Duration::from_secs(10);

const USED: &[Button] = &[
    Button::Confirm,
    Button::Back,
    Button::Action,
    Button::Menu,
    Button::Previous,
];

/// The first is one that SDL lists. The second is one of those that the console
/// makes, and it does not.
#[test]
#[ignore = "needs /dev/uinput"]
fn every_press_of_a_controller_is_heard() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt().with_test_writer().init();
    for (product, version) in [(0x028e, 0x0114), (0x0b00, 0x0001)] {
        hear_presses(product, version)?;
    }
    Ok(())
}

fn hear_presses(product: u16, version: u16) -> Result<(), Box<dyn std::error::Error>> {
    let (sender, all_heard) = mpsc::channel();
    listen(USED, true, move |heard| sender.send(heard).is_ok())?;

    let axis = AbsInfo::new(0, -32768, 32767, 16, 128, 0);
    // The buttons of the kernel's driver, which SDL counts.
    let mut controller = VirtualDevice::builder()?
        .name("Test controller")
        .input_id(InputId::new(BusType::BUS_USB, 0x045e, product, version))
        .with_keys(&AttributeSet::from_iter([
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
        ]))?
        .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_X, axis))?
        .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_Y, axis))?
        .build()?;
    // Plugged in while the program runs, it is found once udev has named it.
    thread::sleep(Duration::from_secs(2));

    // Another controller may already have told its own.
    let mut labels = None;
    let mut hear = || loop {
        match all_heard.recv_timeout(TIMEOUT)? {
            Heard::Hand(new) => labels = Some(new.labels),
            Heard::Button(_, change) => return Ok::<_, RecvTimeoutError>(change),
        }
    };
    let mut press =
        |key: KeyCode, value| controller.emit(&[InputEvent::new(EventType::KEY.0, key.0, value)]);
    // Not used: it stays down and is not heard.
    press(KeyCode::BTN_TR, 1)?;
    for (key, button) in [
        (KeyCode::BTN_SOUTH, Button::Confirm),
        (KeyCode::BTN_EAST, Button::Back),
        // The driver calls the top one so.
        (KeyCode::BTN_WEST, Button::Action),
        (KeyCode::BTN_START, Button::Menu),
        (KeyCode::BTN_TL, Button::Previous),
    ] {
        press(key, 1)?;
        assert_eq!(hear()?, Change::Pressed(button));
        press(key, 0)?;
        assert_eq!(hear()?, Change::Released(button));
    }
    assert_eq!(labels, Some(Labels::Xbox));
    Ok(())
}
