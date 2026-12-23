//! The installer, from its first step to its end, on a console started from the
//! installation medium: with no internal drive large enough, with one, then
//! with two. It chooses French, so that the longer strings show from the
//! second step on.

use std::fs;
use std::path::Path;

use anyhow::Result;
use hearth_test_inputplumber::{DisplayDevice, FakeInputPlumber, FakeUPower};
use hearth_test_udisks::FakeUdisks;

use super::{
    BATTERY, Captures, Console, ENGLISH, STILL, Session, press, qml_warnings, read_log, wait_until,
};

const DISKS: [(&str, &str, u64); 2] = [
    ("nvme0n1", "Example NVMe 512GB", 512_110_190_592),
    ("mmcblk0", "", 63_864_569_856),
];
/// The battery under the charge that an installation asks for, and above the
/// level that UPower warns of.
const SHORT_BATTERY: DisplayDevice = DisplayDevice {
    percentage: 40.0,
    ..BATTERY
};
/// What systemd-repart reports once this much of the system is copied.
const PROGRESS: &str =
    "\u{1e}{\"object\":\"/usr/lib/hearth/install.repart.d/11-usr-a.conf\",\"progress\":42}\n";

/// Goes through the steps, each captured; returns what the checks found.
pub fn capture_all(
    session: &Session,
    plumber: &FakeInputPlumber,
    udisks: &FakeUdisks,
    upower: &FakeUPower,
    data: &Path,
    catalog: &Path,
    engines: &Path,
) -> Result<Vec<String>> {
    session.localed.set_locale(ENGLISH)?;
    let directory = session.installation();
    fs::create_dir_all(directory.join("state"))?;
    fs::write(session.kernel_command_line(), "quiet hearth.installer\n")?;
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
    let logged = |line: &str| {
        wait_until(
            || Ok(read_log(&shell_log)?.contains(line)),
            &format!("{line} in the shell's log"),
        )
    };
    let presses = |events: &[&str]| events.iter().try_for_each(|event| press(plumber, event));

    logged("ready")?;
    capture("1-language")?;
    presses(&["ui_down", "ui_accept"])?;
    logged("language=\"fr_FR\"")?;
    let record = directory.join("state/first-boot.toml");
    wait_until(
        || Ok(fs::read_to_string(&record).is_ok_and(|text| text.contains("\"language\""))),
        "the language step to be recorded",
    )?;
    capture("2-no-drive")?;

    let connect = |(name, model, size): (&str, &str, u64)| {
        udisks.connect(
            name,
            model,
            size,
            &Path::new("/dev/hearth/install").join(name),
        )
    };
    let [internal, small] = DISKS;
    connect(internal)?;
    capture("2-one-drive")?;
    upower.set(SHORT_BATTERY)?;
    capture("2-battery-low")?;
    upower.set(BATTERY)?;
    connect(small)?;
    presses(&["ui_up"])?;
    capture("2-two-drives")?;
    presses(&["ui_down", "ui_accept"])?;
    capture("2-confirm")?;
    presses(&["ui_right", "ui_accept"])?;
    logged("installing")?;
    fs::write(directory.join("progress"), PROGRESS)?;
    capture("2-installing")?;
    presses(&["ui_quick"])?;
    capture("2-installing-menu")?;
    presses(&["ui_quick"])?;
    session.sysupdate.end_installation("failed")?;
    capture("2-failed")?;
    presses(&["ui_accept"])?;
    wait_until(
        || Ok(read_log(&shell_log)?.matches("installing").count() > 1),
        "the installation to start again",
    )?;
    session.sysupdate.end_installation("done")?;
    capture("3-done")?;

    for (name, ..) in DISKS {
        udisks.unplug(name)?;
    }
    drop(shell);
    drop(compositor);
    Ok(qml_warnings(&read_log(&shell_log)?))
}
