//! The first controller, read from `/dev/input`.

use std::thread;
use std::time::Duration;

use anyhow::Result;
use evdev::{AbsoluteAxisCode, Device, EventSummary, KeyCode};

const SEARCH_INTERVAL: Duration = Duration::from_millis(100);

/// Calls `pressed` each time a button of the first controller goes down.
pub fn count_presses(mut pressed: impl FnMut() -> Result<()>) -> Result<()> {
    let mut controller = loop {
        match evdev::enumerate().find(|(_, device)| is_controller(device)) {
            Some((_, device)) => break device,
            None => thread::sleep(SEARCH_INTERVAL),
        }
    };
    loop {
        for event in controller.fetch_events()? {
            if is_press(event.destructure()) {
                pressed()?;
            }
        }
    }
}

fn is_controller(device: &Device) -> bool {
    device
        .supported_keys()
        .is_some_and(|keys| keys.contains(KeyCode::BTN_SOUTH))
}

fn is_press(event: EventSummary) -> bool {
    match event {
        EventSummary::Key(_, _, value) => value == 1,
        EventSummary::AbsoluteAxis(
            _,
            AbsoluteAxisCode::ABS_HAT0X | AbsoluteAxisCode::ABS_HAT0Y,
            value,
        ) => value != 0,
        _ => false,
    }
}
