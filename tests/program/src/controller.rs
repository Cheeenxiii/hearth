//! The controllers, read from `/dev/input`.

use std::collections::HashSet;
use std::io;
use std::thread;
use std::time::Duration;

use anyhow::Result;
use evdev::{AbsoluteAxisCode, Device, EventSummary, KeyCode};
use rustix::io::Errno;

const SEARCH_INTERVAL: Duration = Duration::from_millis(500);

/// Calls `found` with each controller, now or once it connects.
pub fn follow(mut found: impl FnMut(Device)) -> Result<()> {
    let mut followed = HashSet::new();
    loop {
        let controllers: Vec<_> = evdev::enumerate()
            .filter(|(_, device)| is_controller(device))
            .collect();
        followed.retain(|known| controllers.iter().any(|(path, _)| path == known));
        for (path, controller) in controllers {
            if followed.insert(path) {
                found(controller);
            }
        }
        thread::sleep(SEARCH_INTERVAL);
    }
}

/// Calls `pressed` each time a button of the controller goes down, until it disconnects.
pub fn count_presses(
    mut controller: Device,
    mut pressed: impl FnMut() -> Result<()>,
) -> Result<()> {
    loop {
        let events = match controller.fetch_events() {
            Err(error) if is_gone(&error) => return Ok(()),
            events => events?,
        };
        for event in events {
            if is_press(event.destructure()) {
                pressed()?;
            }
        }
    }
}

fn is_gone(error: &io::Error) -> bool {
    Errno::from_io_error(error) == Some(Errno::NODEV)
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
