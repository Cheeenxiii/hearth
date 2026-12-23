//! The first boot of a console without games, with a controller from its
//! first step to home. It chooses French, so that the longer strings show
//! from the second step on.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use hearth_test_inputplumber::FakeInputPlumber;
use hearth_test_udisks::{FakeDrive, FakeUdisks};

use super::{
    Captures, Console, ENGLISH, STILL, Session, fixture, press, qml_warnings, read_log, wait_until,
};

/// The record the shell keeps of the steps completed, in its data.
const RECORD: &str = "first-boot.toml";
/// The time zone of a new console.
const UTC: &str = "UTC";
/// From UTC, the last region, up to Europe.
const REGIONS_UP: usize = 3;
/// The USB drive plugged in on the last step.
const DRIVE: &str = "sda";
/// From the time zone down to Next.
const ROWS_TO_NEXT: usize = 4;

/// Records in `data` that the first boot is done.
pub fn complete(data: &Path) -> Result<()> {
    fs::write(data.join(RECORD), "completed = \"games\"\n").context("cannot write the record")
}

/// Goes through the steps, each captured; returns what the checks found.
pub fn capture_all(
    session: &Session,
    plumber: &FakeInputPlumber,
    udisks: &FakeUdisks,
    data: &Path,
    catalog: &Path,
    engines: &Path,
) -> Result<Vec<String>> {
    session.localed.set_locale(ENGLISH)?;
    session.timedated.set_time_zone(UTC)?;
    let times = session.timedated.times()?.len();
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
    let mut capture = |screen: &str| captures.take(screen, STILL, &|_| true, screen);
    let completed = |step: &str| {
        wait_until(
            || {
                Ok(fs::read_to_string(data.join(RECORD))
                    .is_ok_and(|text| text.contains(&format!("\"{step}\""))))
            },
            &format!("the step {step} to be recorded"),
        )
    };
    let logged = |field: &str| {
        wait_until(
            || Ok(read_log(&shell_log)?.contains(field)),
            &format!("{field} in the shell's log"),
        )
    };
    let presses = |events: &[&str]| events.iter().try_for_each(|event| press(plumber, event));

    logged("ready")?;
    capture("1-language")?;
    presses(&["ui_down", "ui_accept"])?;
    completed("language")?;
    logged("language=\"fr_FR\"")?;

    capture("2-controller")?;
    presses(&["ui_accept"])?;
    capture("2-controller-responds")?;
    presses(&["ui_accept"])?;
    completed("controller")?;

    capture("3-clock")?;
    presses(&["ui_accept"])?;
    capture("3-regions")?;
    presses(&["ui_up"; REGIONS_UP])?;
    presses(&["ui_accept"])?;
    capture("3-cities")?;
    presses(&["ui_accept"])?;
    logged("zone=\"Europe/")?;
    presses(&["ui_down", "ui_accept", "ui_right"])?;
    capture("3-date")?;
    presses(&["ui_back", "ui_down", "ui_accept", "ui_up"])?;
    capture("3-time")?;
    presses(&["ui_accept"])?;
    wait_until(
        || Ok(session.timedated.times()?.len() > times),
        "the clock to be set",
    )?;
    presses(&["ui_down", "ui_right"])?;
    capture("3-twelve-hour")?;
    presses(&["ui_right", "ui_down", "ui_accept"])?;
    completed("date-and-time")?;

    // The largest size, at which the steps before must still fit.
    capture("4-size")?;
    presses(&["ui_down", "ui_down", "ui_accept"])?;
    completed("interface-size")?;
    capture("5-profile")?;
    presses(&["ui_up", "ui_accept"])?;
    capture("5-pictures")?;
    presses(&["ui_right", "ui_accept"])?;
    presses(&["ui_up", "ui_accept"])?;
    capture("5-name")?;
    presses(&["ui_back", "ui_down", "ui_down", "ui_accept"])?;
    completed("profile")?;
    capture("6-games")?;
    presses(&[
        "ui_back",
        "ui_back",
        "ui_back",
        "ui_up",
        "ui_up",
        "ui_up",
        "ui_accept",
    ])?;
    capture("3-date-larger")?;
    presses(&["ui_back", "ui_up", "ui_accept", "ui_accept"])?;
    capture("3-cities-larger")?;
    presses(&["ui_back", "ui_back"])?;
    presses(&["ui_down"; ROWS_TO_NEXT])?;
    capture("3-clock-larger")?;
    presses(&["ui_accept", "ui_accept", "ui_accept"])?;
    presses(&["ui_quick"])?;
    capture("6-menu")?;
    presses(&["ui_quick"])?;
    udisks.plug(&FakeDrive {
        name: DRIVE,
        bus: "usb",
        label: "GAMES",
        size: 64_000_000_000,
        mounts_at: Some(&fixture::usb_drive(data)?),
    })?;
    logged("USB drive read")?;
    capture("6-import")?;
    presses(&["ui_up", "ui_accept"])?;
    capture("6-help")?;
    presses(&["ui_back", "ui_down", "ui_accept"])?;
    completed("games")?;
    capture("import")?;
    presses(&["ui_back"])?;
    capture("home")?;
    udisks.unplug(DRIVE)?;

    if let Some(status) = shell.0.try_wait()? {
        bail!("the shell exited with {status}; see its log");
    }
    drop(shell);
    drop(compositor);
    Ok(qml_warnings(&read_log(&shell_log)?))
}
