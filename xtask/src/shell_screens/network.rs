//! Settings > Network with networks in range: one that fails at first, then is
//! joined, its page, and the password that another one asks for. In French
//! once it is joined, whose strings are longer. Then an update found online.

use std::path::Path;

use anyhow::{Result, bail};
use hearth_test_inputplumber::FakeInputPlumber;
use hearth_test_networkmanager::{EAP, FakeNetworkManager, Outcome, PSK};

use super::layout::{Frame, Home, NETWORK_SECTION, SETTINGS_SECTIONS};
use super::{
    Captures, Console, ENGLISH, FRENCH, MOVING, STILL, Session, first_boot, press, qml_warnings,
    read_log,
};

/// The first one listed: of the strongest ones, the first by name.
const JOINED: &str = "Birch Street";
const STRENGTH: u8 = 90;
/// Each with its signal, in percent, and its security.
const OTHERS: [(&str, u8, u32); 3] = [
    ("Harbour Library", 70, PSK),
    ("Rowan Court", 50, PSK),
    ("Town Hall", 20, EAP),
];
/// `NM_DEVICE_STATE_REASON_IP_CONFIG_UNAVAILABLE`.
const NO_ADDRESS: u32 = 5;
/// The status of a download that systemd-sysupdate gave up.
const FAILED: i32 = 1;

/// Captures the section, a join, a network's page, the clock that follows the
/// network and an update found online; returns what the checks found.
pub fn capture_all(
    session: &Session,
    plumber: &FakeInputPlumber,
    data: &Path,
    catalog: &Path,
    engines: &Path,
) -> Result<Vec<String>> {
    first_boot::complete(data)?;
    session.localed.set_locale(ENGLISH)?;
    let manager = FakeNetworkManager::start(session.bus.address())?;
    manager.access_point(JOINED, STRENGTH, 0)?;
    manager.set_outcome(JOINED, Outcome::Fails(NO_ADDRESS));
    for (name, strength, security) in OTHERS {
        manager.access_point(name, strength, security)?;
    }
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
    let mut take = |screen: &str, still: usize, shows: &dyn Fn(&Home, &Frame) -> bool| {
        captures.take(
            screen,
            still,
            &|frame| shows(&Home::new(frame), frame),
            screen,
        )
    };
    let presses = |actions: &[&str]| actions.iter().try_for_each(|action| press(plumber, action));
    let shows_dialog = |layout: &Home, frame: &Frame| layout.check_dialog(frame, 0).is_empty();

    take("home", STILL, &|layout, frame| layout.shows_home(frame))?;
    presses(&["ui_down", "ui_right", "ui_right", "ui_accept"])?;
    for _ in 0..NETWORK_SECTION {
        press(plumber, "ui_down")?;
    }
    // Past airplane mode, the wired connection and Wi-Fi.
    presses(&["ui_right", "ui_down", "ui_down", "ui_down"])?;
    take("list", STILL, &|layout, frame| layout.shows_settings(frame))?;
    press(plumber, "ui_accept")?;
    take("join-failed", STILL, &shows_dialog)?;
    manager.set_outcome(JOINED, Outcome::Hangs);
    press(plumber, "ui_accept")?;
    take("joining", MOVING, &|layout, frame| {
        !layout.shows_settings(frame) && !shows_dialog(layout, frame)
    })?;
    session.localed.set_locale(FRENCH)?;
    manager.resume(JOINED, Outcome::Works(None))?;
    take("joined", STILL, &|layout, frame| {
        layout.shows_settings(frame)
    })?;
    press(plumber, "ui_accept")?;
    take("page", STILL, &|layout, frame| {
        layout.shows_settings_list(frame, 0)
    })?;
    presses(&["ui_down", "ui_accept"])?;
    take("forget", STILL, &shows_dialog)?;
    presses(&["ui_back", "ui_back", "ui_down", "ui_accept"])?;
    take("password", STILL, &|layout, frame| {
        !layout.shows_settings(frame)
    })?;
    session.timedated.follow_network(true)?;
    session.timedated.time_server_answers()?;
    // Language and region comes right after, and the clock on its fourth row.
    presses(&["ui_back", "ui_back", "ui_down", "ui_right"])?;
    presses(&["ui_down", "ui_down", "ui_down", "ui_accept"])?;
    take("clock", STILL, &|layout, frame| {
        layout.shows_settings_list(frame, 0)
    })?;
    session.timedated.follow_network(false)?;
    presses(&["ui_back"; 4])?;
    take("update-notice", STILL, &|layout, frame| {
        layout.shows_home(frame) && layout.shows_a_notice(frame)
    })?;
    take("home-connected", STILL, &|layout, frame| {
        layout.shows_home(frame)
    })?;

    // The row under the games keeps its focus on Settings.
    presses(&["ui_down", "ui_accept"])?;
    // Network comes before System.
    for _ in 0..SETTINGS_SECTIONS {
        press(plumber, "ui_down")?;
    }
    presses(&["ui_right", "ui_accept"])?;
    take("update-online", STILL, &|layout, frame| {
        layout.check_stage(frame, 0).is_empty()
    })?;
    press(plumber, "ui_accept")?;
    take("update-downloading", STILL, &|layout, frame| {
        layout.shows_stage(frame)
    })?;
    session.sysupdate.end(FAILED)?;
    take("update-not-downloaded", STILL, &|layout, frame| {
        layout.shows_stage(frame)
    })?;

    if let Some(status) = shell.0.try_wait()? {
        bail!("the shell exited with {status}; see its log");
    }
    drop(shell);
    drop(compositor);
    // The consoles after this one have no network hardware.
    manager.stop()?;
    Ok(qml_warnings(&read_log(&shell_log)?))
}
