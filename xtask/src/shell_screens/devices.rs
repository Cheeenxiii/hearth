//! Settings > Controllers with two controllers connected, the page and the test
//! of one, the order of the players, a controller paired by Bluetooth, its page,
//! the pairing of others with their codes, then that of headphones and their
//! page in Settings > Sound, then airplane mode, in Settings and in
//! quick access. In French from the paired controller on, as its strings are
//! longer.

use std::path::Path;
use std::thread;

use anyhow::{Result, bail};
use hearth_test_bluez::{FakeBluez, Script};
use hearth_test_inputplumber::{
    FakeInputPlumber, GamepadAxis, GamepadButton, capabilities, report,
};

use super::layout::{Frame, Home, NETWORK_SECTION};
use super::{
    ACCEPT_SWALLOW, Captures, Console, ENGLISH, FRENCH, MOVING, STILL, Session, first_boot, press,
    press_on, qml_warnings, read_log,
};

const PAIRED: &str = "dev_AA_00_00_00_00_01";
const GAMEPAD: &str = "dev_AA_00_00_00_00_02";
const KEYBOARD: &str = "dev_AA_00_00_00_00_03";
const HEADPHONES: &str = "dev_AA_00_00_00_00_04";
const CODE: u32 = 482_915;
/// The place of Controllers among the sections, right before Network.
const CONTROLLERS_SECTION: usize = NETWORK_SECTION - 1;

/// The controller of the second player.
const TESTED: u32 = 1;

/// Captures the section, the pages of a controller, the order of the players, a
/// device's page, the pairings and airplane mode; returns what the checks found.
pub fn capture_all(
    session: &Session,
    plumber: &FakeInputPlumber,
    data: &Path,
    catalog: &Path,
    engines: &Path,
) -> Result<Vec<String>> {
    first_boot::complete(data)?;
    session.localed.set_locale(ENGLISH)?;
    let bluez = FakeBluez::start(session.bus.address())?;
    bluez.bring_paired(PAIRED, "8BitDo Ultimate Wireless")?;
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
    let shows_settings = |layout: &Home, frame: &Frame| layout.shows_settings(frame);
    let shows_stage = |layout: &Home, frame: &Frame| layout.shows_stage(frame);
    let shows_dialog = |layout: &Home, frame: &Frame| layout.check_dialog(frame, 0).is_empty();

    bluez.wait_for_agent()?;
    take("home", STILL, &|layout, frame| layout.shows_home(frame))?;
    presses(&["ui_down", "ui_right", "ui_right", "ui_accept"])?;
    for _ in 0..CONTROLLERS_SECTION {
        press(plumber, "ui_down")?;
    }
    press(plumber, "ui_right")?;
    take("controllers", STILL, &shows_settings)?;
    presses(&["ui_down", "ui_accept"])?;
    take("controller", STILL, &|layout, frame| {
        layout.shows_settings_list(frame, 0)
    })?;
    plumber.set_debug_capabilities(capabilities());
    press(plumber, "ui_accept")?;
    let shows_test = |layout: &Home, frame: &Frame| {
        layout.shows_settings(frame) && !layout.shows_settings_list(frame, 0)
    };
    plumber.wait_debug_target(TESTED)?;
    take("controller-test", STILL, &shows_test)?;
    let held = [
        GamepadButton::DpadUp,
        GamepadButton::North,
        GamepadButton::R1,
    ];
    let moved = [
        (GamepadAxis::L2, 0.6),
        (GamepadAxis::LeftX, -0.8),
        (GamepadAxis::LeftY, 0.35),
    ];
    plumber.emit_report(TESTED, &report(&held, &moved))?;
    take("controller-test-held", STILL, &shows_test)?;
    // The other controller keeps navigating. Past the second controller,
    // Confirm button, Buttons in games and Vibration.
    presses(&["ui_back", "ui_back"])?;
    presses(&["ui_down", "ui_down", "ui_down", "ui_down", "ui_accept"])?;
    take("player-order", STILL, &shows_stage)?;
    press_on(plumber, TESTED, "ui_accept")?;
    take("player-order-one", STILL, &shows_stage)?;
    // Past Pair a controller.
    presses(&["ui_back", "ui_down", "ui_down"])?;
    take("list", STILL, &shows_settings)?;
    session.localed.set_locale(FRENCH)?;
    take("list-french", STILL, &shows_settings)?;
    press(plumber, "ui_accept")?;
    take("page", STILL, &|layout, frame| {
        layout.shows_settings_list(frame, 0)
    })?;
    press(plumber, "ui_accept")?;
    take("forget", STILL, &shows_dialog)?;
    presses(&["ui_back", "ui_back", "ui_up", "ui_accept"])?;
    take("searching", MOVING, &shows_stage)?;
    bluez.bring(
        GAMEPAD,
        "Xbox Wireless Controller",
        "input-gaming",
        &[Script::DoesNotAnswer, Script::JustWorks],
    )?;
    bluez.bring(
        KEYBOARD,
        "Keychron K3",
        "input-keyboard",
        &[Script::Type(CODE), Script::Confirm(CODE)],
    )?;
    bluez.wait_for_call("StartDiscovery", "")?;
    take("found", MOVING, &|layout, frame| {
        layout.shows_found_devices(frame, 3)
    })?;
    // The paired one, in pairing mode too, comes first.
    presses(&["ui_down", "ui_accept"])?;
    bluez.wait_for_call("Pair", GAMEPAD)?;
    take("failed", MOVING, &shows_stage)?;
    // A was for what showed before the end of the pairing.
    let accept_again = || {
        thread::sleep(ACCEPT_SWALLOW);
        press(plumber, "ui_accept")
    };
    press(plumber, "ui_down")?;
    accept_again()?;
    take("type-code", STILL, &|layout, frame| {
        !layout.shows_stage(frame)
    })?;
    press(plumber, "ui_back")?;
    accept_again()?;
    take("compare-code", STILL, &shows_dialog)?;
    presses(&["ui_back", "ui_up"])?;
    accept_again()?;
    take("paired", STILL, &shows_settings)?;
    // Past Volume, where there is a sound output, and Interface sounds.
    presses(&["ui_back", "ui_up", "ui_right", "ui_down", "ui_down"])?;
    take("sound", STILL, &shows_settings)?;
    press(plumber, "ui_accept")?;
    bluez.bring(
        HEADPHONES,
        "WH-1000XM5",
        "audio-headphones",
        &[Script::JustWorks],
    )?;
    take("headphones-found", MOVING, &|layout, frame| {
        layout.shows_found_devices(frame, 1)
    })?;
    press(plumber, "ui_accept")?;
    take("headphones-paired", STILL, &shows_settings)?;
    accept_again()?;
    take("headphones", STILL, &|layout, frame| {
        layout.shows_settings_list(frame, 0)
    })?;
    presses(&["ui_back", "ui_back", "ui_down", "ui_down", "ui_right"])?;
    take("network", STILL, &shows_settings)?;
    press(plumber, "ui_accept")?;
    take("airplane-mode", STILL, &shows_settings)?;
    presses(&["ui_back", "ui_up"])?;
    take("list-airplane-mode", STILL, &shows_settings)?;
    presses(&["ui_quick", "ui_down"])?;
    take("quick-access", STILL, &|layout, frame| {
        layout.shows_menu(frame)
    })?;
    presses(&["ui_quick", "ui_back"])?;
    take("home-airplane-mode", STILL, &|layout, frame| {
        layout.shows_home(frame)
    })?;

    if let Some(status) = shell.0.try_wait()? {
        bail!("the shell exited with {status}; see its log");
    }
    drop(shell);
    drop(compositor);
    // The consoles after this one have no Bluetooth.
    bluez.stop()?;
    Ok(qml_warnings(&read_log(&shell_log)?))
}
