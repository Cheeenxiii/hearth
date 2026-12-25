//! The life of a console: the boot scene while the library opens, home, a
//! shell that goes and the next one, and the boot scene again at a shutdown.

use std::path::Path;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, ensure};

use crate::shell_screens::engine::Engine;
use crate::shell_screens::layout::{Frame, Home};
use crate::shell_screens::logind::FakeLogind;
use crate::shell_screens::{
    ENGLISH, MOVING, OUTPUT, STILL, ServiceContract, Session, TIMEOUT, await_capture, logged,
    qml_warnings, read_log, wait_until,
};

pub const GAMES: usize = 3;
/// More than a shell takes to show its first frame, once connected.
const FIRST_FRAME: Duration = Duration::from_secs(1);

/// Captures the life of a console; returns what the checks found.
pub fn capture(
    session: &Session,
    engine: &Engine,
    data: &Path,
    catalog: &Path,
) -> Result<Vec<String>> {
    session.localed.set_locale(ENGLISH)?;
    let logind = FakeLogind::start(session.bus.address())?;
    let _compositor = session.start_compositor()?;
    let notify = session.notification_socket()?;
    let capture_until = |screen: &str, still: usize, shows: fn(&Home, &Frame) -> bool| {
        let path = session.out.join(format!("{}-{screen}.png", session.name));
        await_capture(&session.control(), OUTPUT, &path, still, &|frame| {
            shows(&Home::new(frame), frame)
        })
        .with_context(|| format!("waiting for {screen}"))
    };
    let capture = |screen: &str, shows| capture_until(screen, STILL, shows);

    // The first shell: the library opens once the engines are read.
    let held = engine.hold_manifests(&session.runtime.join("engines"))?;
    let log = session.log_path("first-shell");
    let shell = session.start_shell(data, catalog, held.dir(), &log)?;
    capture_until("boot", MOVING, Home::shows_boot_scene)?;
    let mut contract = ServiceContract::default();
    contract.read(&notify, &log)?;
    ensure!(
        contract == ServiceContract::default(),
        "the boot scene counts as home: {contract:?}"
    );
    held.release(TIMEOUT)?;
    capture("home", Home::shows_home)?;
    let inhibitor = logind.inhibitor(TIMEOUT)?;
    contract.read(&notify, &log)?;
    let mut failures = contract.check();
    failures.extend(qml_warnings(&read_log(&log)?));
    drop(shell);
    inhibitor.wait_release(TIMEOUT)?;
    capture("home-retained", Home::shows_home)?;

    // The next one shows nothing before its home.
    let held = engine.hold_manifests(&session.runtime.join("engines-again"))?;
    let log = session.log_path("next-shell");
    let shell = session.start_shell(data, catalog, held.dir(), &log)?;
    wait_until(
        || Ok(logged(&read_log(&session.log_path("compositor"))?, "shell bound") == 2),
        "the next shell",
    )?;
    thread::sleep(FIRST_FRAME);
    capture("home-starting", Home::shows_home)?;
    let mut contract = ServiceContract::default();
    contract.read(&notify, &log)?;
    ensure!(
        contract == ServiceContract::default(),
        "the retained frame counts as home: {contract:?}"
    );
    held.release(TIMEOUT)?;
    wait_until(
        || {
            contract.read(&notify, &log)?;
            Ok(contract.check().is_empty())
        },
        "the next shell's home",
    )?;
    capture("home-next", Home::shows_home)?;

    let inhibitor = logind.inhibitor(TIMEOUT)?;
    ensure!(inhibitor.is_held(), "nothing holds a shutdown back");
    logind.shut_down()?;
    inhibitor.wait_release(TIMEOUT)?;
    ensure!(
        logged(&read_log(&log)?, "boot scene shown") > 0,
        "the shutdown goes on before the boot scene shows"
    );
    capture("shutdown", Home::shows_flame_out)?;
    failures.extend(qml_warnings(&read_log(&log)?));
    drop(shell);
    capture("shutdown-retained", Home::shows_flame_out)?;
    Ok(failures)
}
