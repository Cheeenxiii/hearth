//! A console that no controller is connected to: over home, it asks for one and
//! pairs the gamepad in pairing mode that it finds. The dialog of a critical
//! battery opens over that, and home shows once controllers are connected and
//! the dialog is closed. In French after the first capture, whose strings are
//! longer.

use std::path::Path;

use anyhow::{Result, bail};
use hearth_test_bluez::{FakeBluez, Script};
use hearth_test_inputplumber::{FakeInputPlumber, FakeUPower};

use super::layout::{CONTROLLERS, Home};
use super::{
    BATTERY, CONTROLLER, CRITICAL_BATTERY, Captures, Console, ENGLISH, FRENCH, MOVING, SHELL_MODE,
    STILL, Session, first_boot, press, qml_warnings, read_log, wait_until,
};

const GAMEPAD: &str = "dev_AA_00_00_00_00_01";
const GAMEPAD_NAME: &str = "Xbox Wireless Controller";

/// Captures what the console asks for as Bluetooth comes, finds a gamepad and
/// goes; returns what the checks found.
pub fn capture_all(
    session: &Session,
    upower: &FakeUPower,
    data: &Path,
    catalog: &Path,
    engines: &Path,
) -> Result<Vec<String>> {
    first_boot::complete(data)?;
    session.localed.set_locale(ENGLISH)?;
    let mut plumber = FakeInputPlumber::start(session.bus)?;
    let Console {
        compositor,
        mut shell,
        control,
        notify: _notify,
        shell_log,
    } = session.start(data, catalog, engines)?;
    let mut captures = Captures {
        session,
        shell: &mut shell,
        control: &control,
        last: None,
    };
    let mut asks = |screen: &str, still: usize| {
        let over_home = |frame: &_| !Home::new(frame).shows_home(frame);
        captures.take(screen, still, &over_home, screen)
    };

    wait_until(
        || Ok(read_log(&shell_log)?.contains("no controller")),
        "the console to miss its controller",
    )?;
    asks("cable", STILL)?;
    session.localed.set_locale(FRENCH)?;
    asks("cable-french", STILL)?;
    let bluez = FakeBluez::start(session.bus.address())?;
    bluez.wait_for_agent()?;
    bluez.wait_for_call("StartDiscovery", "")?;
    asks("searching", MOVING)?;
    bluez.bring(GAMEPAD, GAMEPAD_NAME, "input-gaming", &[Script::Hangs])?;
    bluez.wait_for_call("Pair", GAMEPAD)?;
    asks("connecting", MOVING)?;
    bluez.remove_adapter()?;
    asks("failed", STILL)?;
    upower.set(CRITICAL_BATTERY)?;
    captures.take(
        "battery-critical",
        MOVING,
        &|frame| Home::new(frame).check_dialog(frame, 0).is_empty(),
        "the dialog of a critical battery over what the console asks for",
    )?;

    for _ in 0..CONTROLLERS {
        plumber.add_device()?;
    }
    plumber.wait_mode(CONTROLLER, SHELL_MODE)?;
    press(&plumber, "ui_back")?;
    upower.set(BATTERY)?;
    let home = captures.take(
        "home",
        STILL,
        &|frame| Home::new(frame).shows_home(frame),
        "home once controllers are connected",
    )?;
    let failures = Home::new(&home).check_controllers(&home);
    if let Some(status) = shell.0.try_wait()? {
        bail!("the shell exited with {status}; see its log");
    }
    drop(shell);
    drop(compositor);
    Ok([failures, qml_warnings(&read_log(&shell_log)?)].concat())
}
