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

#[test]
#[ignore = "needs /dev/uinput"]
fn every_press_of_a_controller_is_heard() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt().with_test_writer().init();
    let (sender, all_heard) = mpsc::channel();
    let used = &[Button::Confirm, Button::Back, Button::Action];
    listen(used, true, move |heard| sender.send(heard).is_ok())?;

    let axis = AbsInfo::new(0, -32768, 32767, 16, 128, 0);
    let mut controller = VirtualDevice::builder()?
        .name("Test controller")
        .input_id(InputId::new(BusType::BUS_USB, 0x045e, 0x028e, 0x0114))
        .with_keys(&AttributeSet::from_iter([
            KeyCode::BTN_SOUTH,
            KeyCode::BTN_EAST,
            KeyCode::BTN_NORTH,
            KeyCode::BTN_WEST,
            KeyCode::BTN_START,
            KeyCode::BTN_SELECT,
            KeyCode::BTN_MODE,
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
    for (key, button) in [
        (KeyCode::BTN_SOUTH, Button::Confirm),
        (KeyCode::BTN_EAST, Button::Back),
        // The driver of the Xbox controllers calls the top one so.
        (KeyCode::BTN_WEST, Button::Action),
    ] {
        // One that the program does not use is not heard.
        controller.emit(&[InputEvent::new(EventType::KEY.0, KeyCode::BTN_START.0, 1)])?;
        controller.emit(&[InputEvent::new(EventType::KEY.0, key.0, 1)])?;
        assert_eq!(hear()?, Change::Pressed(button));
        controller.emit(&[InputEvent::new(EventType::KEY.0, key.0, 0)])?;
        assert_eq!(hear()?, Change::Released(button));
    }
    assert_eq!(labels, Some(Labels::Xbox));
    Ok(())
}
