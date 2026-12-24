//! Control socket of the headless backend: plugs, unplugs, touches and
//! captures virtual displays, and presses the keys of a virtual keyboard.
//!
//! One command per line, one reply per command:
//!
//! ```text
//! connect NAME:WIDTHxHEIGHT[:PANEL-ORIENTATION] [MAKE/MODEL/SERIAL]
//! replace NAME:WIDTHxHEIGHT[:PANEL-ORIENTATION] [MAKE/MODEL/SERIAL]
//! disconnect NAME
//! capture NAME PATH
//! touchscreen NAME
//! no-touchscreen NAME
//! touch NAME down ID X Y
//! touch NAME motion ID X Y
//! touch NAME up ID
//! touch NAME cancel
//! keyboard ID SYSPATH [built-in|part]
//! no-keyboard ID
//! hinge ID
//! hinge ID open
//! hinge ID folded
//! no-hinge ID
//! key CODE down [KEYBOARD]
//! key CODE up [KEYBOARD]
//! ```
//!
//! The reply is `ok` or `error MESSAGE`. A display connected without make,
//! model and serial has no EDID. `replace` swaps the display of a connector
//! for another in one change.
//!
//! `capture` writes the output's last frame as a PNG; the frame is the one
//! that was scanned out, panel orientation included. Arguments are separated
//! by whitespace, so paths and identities cannot contain any.
//!
//! `touchscreen` gives a connected display a touch screen, and
//! `no-touchscreen` takes it away, as `disconnect` and `replace` do. X and Y
//! go from 0 to 1 across the width and height of the panel in its native
//! orientation, so a touch turns with the picture. ID, from 0 to 65535, names
//! one finger, among those of every touch screen, from its `down` to its `up`.
//! `cancel` takes back every touch of the touch screen, whose fingers are then
//! up. Each `touch` command is one frame of the touch screen.
//!
//! `keyboard` connects a keyboard whose driver is bound to the device at
//! SYSPATH, one of the machine's own with `built-in`, only the media keys of
//! one with `part`, and `no-keyboard` disconnects it. `hinge` connects a
//! device that tells whether the machine is folded, or has it tell, and
//! `no-hinge` disconnects it.
//! CODE is that of the kernel's `input-event-codes.h`: 114 is
//! `KEY_VOLUMEDOWN`. The key is that of KEYBOARD, or else of a keyboard that
//! the compositor does not know.

use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

use anyhow::Context;
use smithay::backend::input::{KeyState, TouchSlot};
use smithay::input::keyboard::Keycode;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction};
use smithay::utils::{Point, Raw};

use crate::backend::Backend;
use crate::backend::headless::VirtualOutputSpec;
use crate::displays::Identity;
use crate::input::keyboards::{KeyDeviceFacts, KeyDeviceKind};
use crate::input::monotonic_ms;
use crate::state::State;

/// Longest accepted command line, in bytes.
const MAX_LINE: usize = 4096;

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Connect(VirtualOutputSpec, Option<Identity>),
    Replace(VirtualOutputSpec, Option<Identity>),
    Disconnect(String),
    Capture {
        output: String,
        path: PathBuf,
    },
    AttachTouchScreen(String),
    DetachTouchScreen(String),
    Touch {
        output: String,
        action: TouchAction,
    },
    AttachKeyboard {
        id: String,
        facts: KeyDeviceFacts,
    },
    DetachKeyboard(String),
    AttachHinge(String),
    MoveHinge {
        id: String,
        folded: bool,
    },
    DetachHinge(String),
    Key {
        key: Keycode,
        state: KeyState,
        keyboard: Option<String>,
    },
}

/// What happens on a touch screen. A finger is named by its id; its point is
/// from 0 to 1 across the panel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TouchAction {
    Down(u16, Point<f64, Raw>),
    Motion(u16, Point<f64, Raw>),
    Up(u16),
    Cancel,
}

impl Command {
    pub fn parse(line: &str) -> anyhow::Result<Command> {
        let mut words = line.split_whitespace();
        let command = match (words.next(), words.next(), words.next()) {
            (Some("connect"), Some(spec), identity) => {
                Command::Connect(spec.parse()?, identity.map(parse_identity).transpose()?)
            }
            (Some("replace"), Some(spec), identity) => {
                Command::Replace(spec.parse()?, identity.map(parse_identity).transpose()?)
            }
            (Some("disconnect"), Some(name), None) => Command::Disconnect(name.to_owned()),
            (Some("capture"), Some(name), Some(path)) => Command::Capture {
                output: name.to_owned(),
                path: PathBuf::from(path),
            },
            (Some("touchscreen"), Some(name), None) => Command::AttachTouchScreen(name.to_owned()),
            (Some("no-touchscreen"), Some(name), None) => {
                Command::DetachTouchScreen(name.to_owned())
            }
            (Some("touch"), Some(name), Some(action)) => Command::Touch {
                output: name.to_owned(),
                action: parse_touch(action, &mut words)?,
            },
            (Some("keyboard"), Some(id), Some(syspath)) => Command::AttachKeyboard {
                id: id.to_owned(),
                facts: KeyDeviceFacts {
                    syspath: syspath.to_owned(),
                    hardware: syspath.to_owned(),
                    kind: parse_key_device_kind(words.next())?,
                },
            },
            (Some("no-keyboard"), Some(id), None) => Command::DetachKeyboard(id.to_owned()),
            (Some("hinge"), Some(id), None) => Command::AttachHinge(id.to_owned()),
            (Some("hinge"), Some(id), Some(posture)) => Command::MoveHinge {
                id: id.to_owned(),
                folded: parse_folded(posture)?,
            },
            (Some("no-hinge"), Some(id), None) => Command::DetachHinge(id.to_owned()),
            (Some("key"), Some(code), Some(action)) => Command::Key {
                key: parse_key(code)?,
                state: parse_key_state(action)?,
                keyboard: words.next().map(str::to_owned),
            },
            _ => anyhow::bail!("unknown command `{line}`"),
        };
        anyhow::ensure!(words.next().is_none(), "unexpected arguments in `{line}`");
        Ok(command)
    }
}

fn parse_identity(identity: &str) -> anyhow::Result<Identity> {
    let mut parts = identity.split('/').map(str::to_owned);
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(make), Some(model), Some(serial), None) => Ok(Identity {
            make,
            model,
            serial,
        }),
        _ => anyhow::bail!("expected MAKE/MODEL/SERIAL, got `{identity}`"),
    }
}

/// XKB numbers the keys from 8 above the kernel's codes.
fn parse_key(code: &str) -> anyhow::Result<Keycode> {
    let code: u16 = code
        .parse()
        .with_context(|| format!("expected a key code from 0 to 65535, got `{code}`"))?;
    Ok(Keycode::new(u32::from(code) + 8))
}

fn parse_key_state(action: &str) -> anyhow::Result<KeyState> {
    match action {
        "down" => Ok(KeyState::Pressed),
        "up" => Ok(KeyState::Released),
        _ => anyhow::bail!("expected down or up, got `{action}`"),
    }
}

fn parse_key_device_kind(word: Option<&str>) -> anyhow::Result<KeyDeviceKind> {
    match word {
        None => Ok(KeyDeviceKind::Keyboard { built_in: false }),
        Some("built-in") => Ok(KeyDeviceKind::Keyboard { built_in: true }),
        Some("part") => Ok(KeyDeviceKind::Other),
        Some(word) => anyhow::bail!("expected built-in or part, got `{word}`"),
    }
}

fn parse_folded(posture: &str) -> anyhow::Result<bool> {
    match posture {
        "folded" => Ok(true),
        "open" => Ok(false),
        _ => anyhow::bail!("expected open or folded, got `{posture}`"),
    }
}

fn parse_touch<'a>(
    action: &str,
    words: &mut impl Iterator<Item = &'a str>,
) -> anyhow::Result<TouchAction> {
    if action == "cancel" {
        return Ok(TouchAction::Cancel);
    }
    let id = words.next().context("expected the ID of a finger")?;
    let id = id
        .parse()
        .with_context(|| format!("expected an ID from 0 to 65535, got `{id}`"))?;
    match action {
        "down" => Ok(TouchAction::Down(id, parse_point(words)?)),
        "motion" => Ok(TouchAction::Motion(id, parse_point(words)?)),
        "up" => Ok(TouchAction::Up(id)),
        _ => anyhow::bail!("expected down, motion, up or cancel, got `{action}`"),
    }
}

fn parse_point<'a>(words: &mut impl Iterator<Item = &'a str>) -> anyhow::Result<Point<f64, Raw>> {
    let mut coordinate = || {
        let word = words.next().context("expected X and Y")?;
        word.parse()
            .ok()
            .filter(|value| (0.0..=1.0).contains(value))
            .with_context(|| format!("expected a position from 0 to 1, got `{word}`"))
    };
    Ok(Point::from((coordinate()?, coordinate()?)))
}

/// The bound control socket; its file is removed when dropped.
#[derive(Debug)]
pub struct ControlSocket {
    path: PathBuf,
}

impl Drop for ControlSocket {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_file(&self.path) {
            tracing::warn!(path = %self.path.display(), %error, "cannot remove the control socket");
        }
    }
}

/// Listens on `path` for control connections. The path must not exist.
pub fn listen(
    loop_handle: &LoopHandle<'static, State>,
    path: PathBuf,
) -> anyhow::Result<ControlSocket> {
    let listener =
        UnixListener::bind(&path).with_context(|| format!("cannot bind {}", path.display()))?;
    let socket = ControlSocket { path };
    listener.set_nonblocking(true)?;
    loop_handle
        .insert_source(
            Generic::new(listener, Interest::READ, Mode::Level),
            |_, listener, state| {
                loop {
                    match listener.accept() {
                        Ok((stream, _)) => accept(state, stream),
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                        Err(error) => {
                            tracing::warn!(%error, "cannot accept a control connection");
                            break;
                        }
                    }
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(|e| e.error)?;
    tracing::info!(path = %socket.path.display(), "control socket listening");
    Ok(socket)
}

fn accept(state: &mut State, stream: UnixStream) {
    if let Err(error) = stream.set_nonblocking(true) {
        tracing::warn!(%error, "cannot configure a control connection");
        return;
    }
    let mut pending = Vec::new();
    let source = state.hearth.loop_handle.insert_source(
        Generic::new(stream, Interest::READ, Mode::Level),
        move |_, stream, state| serve(state, stream, &mut pending),
    );
    if let Err(error) = source {
        tracing::warn!(error = %error.error, "cannot watch a control connection");
    }
}

/// Reads what the client sent and answers every complete line.
fn serve(
    state: &mut State,
    mut stream: &UnixStream,
    pending: &mut Vec<u8>,
) -> io::Result<PostAction> {
    let mut buffer = [0u8; 1024];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => return Ok(PostAction::Remove),
            Ok(n) => {
                pending.extend_from_slice(&buffer[..n]);
                if pending.len() > MAX_LINE && !pending.contains(&b'\n') {
                    return Ok(PostAction::Remove);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Ok(PostAction::Remove),
        }
    }
    while let Some(end) = pending.iter().position(|&b| b == b'\n') {
        let line: Vec<u8> = pending.drain(..=end).collect();
        let result = match std::str::from_utf8(&line) {
            Ok(line) => execute(state, line.trim()),
            Err(_) => Err(anyhow::anyhow!("command is not UTF-8")),
        };
        let reply = match result {
            Ok(()) => "ok\n".to_owned(),
            Err(error) => format!("error {error:#}\n"),
        };
        // A reply is a few bytes and the client reads one per command; a
        // client that lets its socket buffer fill is dropped.
        if stream.write_all(reply.as_bytes()).is_err() {
            return Ok(PostAction::Remove);
        }
    }
    Ok(PostAction::Continue)
}

fn execute(state: &mut State, line: &str) -> anyhow::Result<()> {
    let command = Command::parse(line)?;
    let Backend::Headless(headless) = &mut state.backend else {
        anyhow::bail!("the control socket only drives the headless backend");
    };
    match command {
        Command::Connect(spec, identity) => headless.connect(&mut state.hearth, spec, identity),
        Command::Replace(spec, identity) => {
            let name = spec.name.clone();
            headless.replace(&mut state.hearth, spec, identity)?;
            state.touch_screen_removed(&name);
            Ok(())
        }
        Command::Disconnect(name) => {
            headless.disconnect(&mut state.hearth, &name)?;
            state.touch_screen_removed(&name);
            Ok(())
        }
        Command::Capture { output, path } => headless.capture(&output, &path),
        Command::AttachTouchScreen(name) => {
            headless.attach_touch_screen(&name)?;
            state.touch_screen_added(&name, Some(&name));
            Ok(())
        }
        Command::DetachTouchScreen(name) => {
            headless.detach_touch_screen(&name)?;
            state.touch_screen_removed(&name);
            Ok(())
        }
        Command::Touch { output, action } => touch(state, &output, action),
        Command::AttachKeyboard { id, facts } => {
            state.hearth.key_device_added(&id, facts);
            Ok(())
        }
        Command::DetachKeyboard(id) => {
            state.hearth.key_device_removed(&id);
            Ok(())
        }
        Command::DetachHinge(id) => {
            state.hearth.hinge_removed(&id);
            Ok(())
        }
        Command::AttachHinge(id) => {
            state.hearth.hinge_added(&id);
            Ok(())
        }
        Command::MoveHinge { id, folded } => {
            state.hearth.hinge_moved(&id, folded);
            Ok(())
        }
        Command::Key {
            key,
            state: key_state,
            keyboard,
        } => {
            let keyboard = keyboard.unwrap_or_default();
            state.keyboard_key(&keyboard, key, key_state, monotonic_ms());
            Ok(())
        }
    }
}

/// Carries out `action` on the touch screen of `output`, as one frame.
fn touch(state: &mut State, output: &str, action: TouchAction) -> anyhow::Result<()> {
    let Backend::Headless(headless) = &mut state.backend else {
        anyhow::bail!("the control socket only drives the headless backend");
    };
    let slot = |id: u16| TouchSlot::from(Some(u32::from(id)));
    let time_ms = monotonic_ms();
    match action {
        TouchAction::Down(id, point) => {
            headless.finger_down(output, id)?;
            state.touch_down(output, slot(id), point, time_ms);
        }
        TouchAction::Motion(id, point) => {
            headless.finger_moved(output, id)?;
            state.touch_motion(slot(id), point, time_ms);
        }
        TouchAction::Up(id) => {
            headless.finger_up(output, id)?;
            state.touch_up(slot(id), time_ms);
        }
        TouchAction::Cancel => {
            for id in headless.fingers_cancelled(output)? {
                state.touch_cancel(slot(id));
            }
        }
    }
    state.touch_frame();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commands() -> anyhow::Result<()> {
        assert!(matches!(
            Command::parse("connect HDMI-A-1:1920x1080")?,
            Command::Connect(spec, None) if spec.name == "HDMI-A-1"
        ));
        assert!(matches!(
            Command::parse("connect HDMI-A-1:1920x1080 Acme/TV/42")?,
            Command::Connect(_, Some(identity)) if identity.model == "TV"
        ));
        assert!(matches!(
            Command::parse("replace HDMI-A-1:1280x720 Acme/TV/43")?,
            Command::Replace(spec, Some(_)) if spec.mode.w == 1280
        ));
        assert_eq!(
            Command::parse("disconnect HDMI-A-1")?,
            Command::Disconnect("HDMI-A-1".into())
        );
        assert_eq!(
            Command::parse("capture eDP-1 /tmp/frame.png")?,
            Command::Capture {
                output: "eDP-1".into(),
                path: "/tmp/frame.png".into()
            }
        );
        assert_eq!(
            Command::parse("touchscreen eDP-1")?,
            Command::AttachTouchScreen("eDP-1".into())
        );
        assert_eq!(
            Command::parse("no-touchscreen eDP-1")?,
            Command::DetachTouchScreen("eDP-1".into())
        );
        assert_eq!(
            Command::parse("keyboard kbd /sys/devices/kbd")?,
            Command::AttachKeyboard {
                id: "kbd".into(),
                facts: KeyDeviceFacts {
                    syspath: "/sys/devices/kbd".into(),
                    hardware: "/sys/devices/kbd".into(),
                    kind: KeyDeviceKind::Keyboard { built_in: false }
                }
            }
        );
        assert_eq!(
            Command::parse("keyboard kbd /sys/devices/kbd built-in")?,
            Command::AttachKeyboard {
                id: "kbd".into(),
                facts: KeyDeviceFacts {
                    syspath: "/sys/devices/kbd".into(),
                    hardware: "/sys/devices/kbd".into(),
                    kind: KeyDeviceKind::Keyboard { built_in: true }
                }
            }
        );
        assert_eq!(
            Command::parse("hinge lid")?,
            Command::AttachHinge("lid".into())
        );
        for (line, folded) in [("hinge lid folded", true), ("hinge lid open", false)] {
            let id = "lid".to_owned();
            assert_eq!(Command::parse(line)?, Command::MoveHinge { id, folded });
        }
        assert_eq!(
            Command::parse("no-hinge lid")?,
            Command::DetachHinge("lid".into())
        );
        assert_eq!(
            Command::parse("no-keyboard kbd")?,
            Command::DetachKeyboard("kbd".into())
        );
        for (line, action) in [
            (
                "touch eDP-1 down 0 0.25 1",
                TouchAction::Down(0, Point::from((0.25, 1.0))),
            ),
            (
                "touch eDP-1 motion 3 0 0.5",
                TouchAction::Motion(3, Point::from((0.0, 0.5))),
            ),
            ("touch eDP-1 up 3", TouchAction::Up(3)),
            ("touch eDP-1 cancel", TouchAction::Cancel),
        ] {
            let output = "eDP-1".to_owned();
            assert_eq!(Command::parse(line)?, Command::Touch { output, action });
        }
        let volume_down = Keycode::new(122);
        assert_eq!(
            Command::parse("key 114 down")?,
            Command::Key {
                key: volume_down,
                state: KeyState::Pressed,
                keyboard: None
            }
        );
        assert_eq!(
            Command::parse("key 114 up kbd")?,
            Command::Key {
                key: volume_down,
                state: KeyState::Released,
                keyboard: Some("kbd".into())
            }
        );
        Ok(())
    }

    #[test]
    fn rejects_unknown_or_incomplete_commands() {
        for line in [
            "",
            "reboot",
            "connect",
            "connect HDMI-A-1",
            "connect HDMI-A-1:1920x1080 Acme",
            "connect HDMI-A-1:1920x1080 Acme/TV/42 extra",
            "disconnect",
            "disconnect a b",
            "capture eDP-1",
            "capture eDP-1 /tmp/a.png extra",
            "touchscreen",
            "touchscreen eDP-1 extra",
            "no-touchscreen",
            "key 114",
            "key volume down",
            "key 114 press",
            "touch eDP-1",
            "touch eDP-1 press 0",
            "touch eDP-1 down 0 0.5",
            "touch eDP-1 down 0 0.5 1.1",
            "touch eDP-1 down 0 NaN 0.5",
            "touch eDP-1 down -1 0.5 0.5",
            "touch eDP-1 motion 0",
            "touch eDP-1 up",
            "touch eDP-1 up 0 0.5 0.5",
            "touch eDP-1 cancel 0",
            "keyboard kbd",
            "keyboard kbd /sys/devices/kbd removable",
            "hinge",
            "hinge lid closed",
            "hinge lid open extra",
            "no-hinge",
            "key 114 up kbd extra",
            "no-keyboard",
        ] {
            assert!(Command::parse(line).is_err(), "{line}");
        }
    }
}
