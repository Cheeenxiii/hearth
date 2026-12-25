//! The gamepads of the program in front, listened to only to know that a
//! player is there: InputPlumber gives the compositor none of their events
//! while a program has them (ADR 0012). They are opened through the seat, and
//! never grabbed.

use std::collections::HashMap;
use std::io::{self, ErrorKind};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use anyhow::Context;
use evdev::raw_stream::RawDevice;
use evdev::{AbsInfo, AbsoluteAxisCode, EventSummary, InputEvent};
use smithay::backend::session::Session;
use smithay::backend::session::libseat::LibSeatSession;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction, RegistrationToken};
use smithay::reexports::rustix::fs::OFlags;
use smithay::reexports::udev::{self, EventType, MonitorBuilder};

use super::Drm;
use crate::backend::Backend;
use crate::state::State;

/// The gamepads listened to, by their device node.
#[derive(Default)]
pub struct Gamepads {
    is_listening: bool,
    opened: HashMap<PathBuf, Gamepad>,
}

struct Gamepad {
    /// What the seat opened, to be given back to it.
    fd: OwnedFd,
    source: RegistrationToken,
}

/// Follows the gamepads that come while others are listened to.
pub fn watch(loop_handle: &LoopHandle<'static, State>) -> anyhow::Result<()> {
    let monitor = MonitorBuilder::new()
        .and_then(|monitor| monitor.match_subsystem("input"))
        .and_then(MonitorBuilder::listen)
        .context("cannot watch the input devices")?;
    let source = Generic::new(monitor, Interest::READ, Mode::Level);
    loop_handle
        .insert_source(source, |_, monitor, state| {
            let State { hearth, backend } = state;
            let Backend::Drm(drm) = backend else {
                return Ok(PostAction::Remove);
            };
            for event in monitor.iter() {
                if event.event_type() == EventType::Add && drm.gamepads.is_listening {
                    drm.open_gamepad(&hearth.loop_handle, &event);
                }
            }
            Ok(PostAction::Continue)
        })
        .map_err(|e| e.error)?;
    Ok(())
}

impl Drm {
    pub fn listen_to_gamepads(&mut self, loop_handle: &LoopHandle<'static, State>, listen: bool) {
        let listen = listen && self.is_active();
        if std::mem::replace(&mut self.gamepads.is_listening, listen) == listen {
            return;
        }
        if !listen {
            for (_, gamepad) in std::mem::take(&mut self.gamepads.opened) {
                loop_handle.remove(gamepad.source);
                give_back(&mut self.session, gamepad.fd);
            }
            return;
        }
        if let Err(error) = self.open_gamepads(loop_handle) {
            tracing::error!(%error, "cannot list the input devices");
        }
    }

    fn open_gamepads(&mut self, loop_handle: &LoopHandle<'static, State>) -> io::Result<()> {
        let mut devices = udev::Enumerator::new()?;
        devices.match_subsystem("input")?;
        for device in devices.scan_devices()? {
            self.open_gamepad(loop_handle, &device);
        }
        Ok(())
    }

    fn open_gamepad(&mut self, loop_handle: &LoopHandle<'static, State>, device: &udev::Device) {
        let Some(path) = gamepad_node(device) else {
            return;
        };
        if self.gamepads.opened.contains_key(path) {
            return;
        }
        match self.listen_to(loop_handle, path) {
            Ok(gamepad) => {
                self.gamepads.opened.insert(path.to_owned(), gamepad);
            }
            Err(error) => tracing::warn!("cannot listen to {}: {error:#}", path.display()),
        }
    }

    fn listen_to(
        &mut self,
        loop_handle: &LoopHandle<'static, State>,
        path: &Path,
    ) -> anyhow::Result<Gamepad> {
        let flags = OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK;
        let fd = self.session.open(path, flags)?;
        match listen(loop_handle, path, &fd) {
            Ok(source) => Ok(Gamepad { fd, source }),
            Err(error) => {
                give_back(&mut self.session, fd);
                Err(error)
            }
        }
    }

    /// The gamepad is gone, and its source with it.
    fn gamepad_gone(&mut self, path: &Path) {
        if let Some(gamepad) = self.gamepads.opened.remove(path) {
            give_back(&mut self.session, gamepad.fd);
        }
    }
}

fn give_back(session: &mut LibSeatSession, fd: OwnedFd) {
    if let Err(error) = session.close(fd) {
        tracing::debug!(%error, "the seat had already taken a gamepad back");
    }
}

/// The event node of `device`, if it is a gamepad.
fn gamepad_node(device: &udev::Device) -> Option<&Path> {
    let is_gamepad = device
        .property_value("ID_INPUT_JOYSTICK")
        .is_some_and(|value| value == "1");
    let is_event_node = device.sysname().as_encoded_bytes().starts_with(b"event");
    device.devnode().filter(|_| is_gamepad && is_event_node)
}

fn listen(
    loop_handle: &LoopHandle<'static, State>,
    path: &Path,
    fd: &OwnedFd,
) -> anyhow::Result<RegistrationToken> {
    let mut device = RawDevice::from_fd(fd.try_clone()?).context("not an event device")?;
    let axes: HashMap<AbsoluteAxisCode, AbsInfo> = device
        .get_absinfo()
        .context("cannot read its axes")?
        .collect();
    let path = path.to_owned();
    let source = Generic::new(fd.try_clone()?, Interest::READ, Mode::Level);
    let token = loop_handle
        .insert_source(source, move |_, _, state| {
            let pressed = match device.fetch_events() {
                Ok(mut events) => events.any(|event| is_press(event, &axes)),
                Err(error) if error.kind() == ErrorKind::WouldBlock => false,
                Err(error) => {
                    tracing::debug!(%error, "{} is gone", path.display());
                    if let Backend::Drm(drm) = &mut state.backend {
                        drm.gamepad_gone(&path);
                    }
                    return Ok(PostAction::Remove);
                }
            };
            if pressed {
                state.hearth.player_active();
            }
            Ok(PostAction::Continue)
        })
        .map_err(|e| e.error)?;
    Ok(token)
}

/// Whether a player did this, and not the drift of a stick.
fn is_press(event: InputEvent, axes: &HashMap<AbsoluteAxisCode, AbsInfo>) -> bool {
    match event.destructure() {
        EventSummary::Key(_, _, value) => value != 0,
        EventSummary::AbsoluteAxis(_, axis, value) => axes
            .get(&axis)
            .is_some_and(|info| is_pushed(axis, value, info.minimum(), info.maximum())),
        _ => false,
    }
}

/// Whether `axis` is more than halfway from its rest, which is the middle of
/// its range, or its lowest value for a trigger.
fn is_pushed(axis: AbsoluteAxisCode, value: i32, minimum: i32, maximum: i32) -> bool {
    let [value, minimum, maximum] = [value, minimum, maximum].map(i64::from);
    let is_trigger = matches!(
        axis,
        AbsoluteAxisCode::ABS_Z
            | AbsoluteAxisCode::ABS_RZ
            | AbsoluteAxisCode::ABS_HAT2X
            | AbsoluteAxisCode::ABS_HAT2Y
    );
    if is_trigger {
        2 * (value - minimum) > maximum - minimum
    } else {
        2 * (2 * value - minimum - maximum).abs() > maximum - minimum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stick_that_drifts_is_no_player() {
        let stick = |value| is_pushed(AbsoluteAxisCode::ABS_X, value, -32768, 32767);
        for (value, pushed) in [(0, false), (-9000, false), (20000, true), (-32768, true)] {
            assert_eq!(stick(value), pushed, "{value}");
        }
        let byte = |value| is_pushed(AbsoluteAxisCode::ABS_RY, value, 0, 255);
        for (value, pushed) in [(128, false), (90, false), (0, true), (255, true)] {
            assert_eq!(byte(value), pushed, "{value}");
        }
    }

    #[test]
    fn triggers_rest_at_their_lowest_value_and_the_pad_in_the_middle() {
        let trigger = |value| is_pushed(AbsoluteAxisCode::ABS_Z, value, 0, 255);
        assert_eq!([0, 40, 200].map(trigger), [false, false, true]);
        let pad = |value| is_pushed(AbsoluteAxisCode::ABS_HAT0X, value, -1, 1);
        assert_eq!([-1, 0, 1].map(pad), [true, false, true]);
    }

    #[test]
    fn a_release_is_no_press() {
        let key = |value| InputEvent::new(evdev::EventType::KEY.0, 0x130, value);
        assert!(is_press(key(1), &HashMap::new()));
        assert!(!is_press(key(0), &HashMap::new()));
    }
}
