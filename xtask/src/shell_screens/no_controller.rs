//! A console that no controller is connected to: over home, it asks for one,
//! pairs the gamepad in pairing mode that it finds, and goes on once
//! controllers are connected. In French after the first capture, whose strings
//! are longer.

use std::path::Path;

use anyhow::{Result, bail};
use hearth_test_bluez::{FakeBluez, Script};
use hearth_test_inputplumber::FakeInputPlumber;

use super::layout::{CONTROLLERS, Home};
use super::{
    Captures, Console, ENGLISH, FRENCH, MOVING, STILL, Session, first_boot, qml_warnings, read_log,
    wait_until,
};

const GAMEPAD: &str = "dev_AA_00_00_00_00_01";
const GAMEPAD_NAME: &str = "Xbox Wireless Controller";

/// Captures what the console asks for as Bluetooth comes, finds a gamepad and
/// goes; returns what the checks found.
pub fn capture_all(
    session: &Session,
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

    for _ in 0..CONTROLLERS {
        plumber.add_device()?;
    }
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
