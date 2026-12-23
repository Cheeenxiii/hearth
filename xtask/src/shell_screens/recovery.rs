//! A console whose shell went for good: the recovery client takes its place and
//! asks for the factory reset. The next one, in French, whose strings are
//! longer, asks for a restart.

use std::path::Path;

use anyhow::{Context, Result, ensure};
use hearth_test_inputplumber::FakeInputPlumber;

use super::layout::{Frame, Home};
use super::logind::FakeLogind;
use super::{
    CONTROLLER, ENGLISH, FRENCH, OUTPUT, SHELL_MODE, STILL, ServiceContract, Session, TIMEOUT,
    await_capture, press, qml_warnings, read_log,
};

pub const GAMES: usize = 3;

/// Captures the failure screen and what it leads to; returns what the checks
/// found.
pub fn capture_all(
    session: &Session,
    plumber: &FakeInputPlumber,
    data: &Path,
    catalog: &Path,
    engines: &Path,
) -> Result<Vec<String>> {
    session.localed.set_locale(ENGLISH)?;
    let logind = FakeLogind::start(session.bus.address())?;
    let _compositor = session.start_compositor()?;
    let notify = session.notification_socket()?;
    let capture = |screen: &str, shows: &dyn Fn(&Home, &Frame) -> bool| {
        let path = session.out.join(format!("{}-{screen}.png", session.name));
        await_capture(&session.control(), OUTPUT, &path, STILL, &|frame| {
            shows(&Home::new(frame), frame)
        })
        .with_context(|| format!("waiting for {screen}"))
    };
    let failure =
        |focused: usize| move |home: &Home, frame: &Frame| home.shows_failure(frame, focused);
    let dialog = |focused: usize| {
        move |home: &Home, frame: &Frame| home.check_dialog(frame, focused).is_empty()
    };

    let shell = session.start_shell(data, catalog, engines, &session.log_path("shell"))?;
    capture("home", &Home::shows_home)?;
    let mut contract = ServiceContract::default();
    contract.read(&notify, &session.log_path("shell"))?;
    logind.inhibitor(TIMEOUT)?;
    drop(shell);

    let log = session.log_path("recovery");
    let recovery = session.start_recovery(data, &log)?;
    capture("failure", &failure(0))?;
    let inhibitor = logind.inhibitor(TIMEOUT)?;
    let mut contract = ServiceContract::default();
    contract.read(&notify, &log)?;
    ensure!(
        contract.ready_notifications == 1,
        "the recovery client is not ready once: {contract:?}"
    );
    plumber.wait_mode(CONTROLLER, SHELL_MODE)?;
    press(plumber, "ui_down")?;
    capture("failure-reset", &failure(1))?;
    press(plumber, "ui_accept")?;
    capture("erase", &dialog(0))?;
    press(plumber, "ui_right")?;
    press(plumber, "ui_accept")?;
    capture("reset", &Home::shows_boot_scene)?;
    inhibitor.wait_release(TIMEOUT)?;
    drop(recovery);
    let mut failures = qml_warnings(&read_log(&log)?);

    session.localed.set_locale(FRENCH)?;
    let log = session.log_path("recovery-french");
    let recovery = session.start_recovery(data, &log)?;
    capture("failure-french", &failure(0))?;
    let inhibitor = logind.inhibitor(TIMEOUT)?;
    press(plumber, "ui_down")?;
    press(plumber, "ui_accept")?;
    capture("erase-french", &dialog(0))?;
    press(plumber, "ui_back")?;
    capture("failure-reset-french", &failure(1))?;
    press(plumber, "ui_up")?;
    press(plumber, "ui_accept")?;
    logind.wait_restart(TIMEOUT)?;
    ensure!(
        inhibitor.is_held(),
        "the recovery client does not wait for the shutdown it asked for"
    );
    logind.shut_down()?;
    capture("restart", &Home::shows_boot_scene)?;
    inhibitor.wait_release(TIMEOUT)?;
    drop(recovery);
    failures.extend(qml_warnings(&read_log(&log)?));
    Ok(failures)
}
