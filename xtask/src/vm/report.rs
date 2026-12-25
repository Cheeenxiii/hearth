//! The report that the self-test drive holds once the guest has powered off (ADR 0061).

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};
use memchr::memmem;

use super::scenario::{COMPOSITOR_UNIT, SHELL_UNIT};
use super::twin::Dmi;
use crate::spawn_error;

/// What `hearth-report` says as it begins, and what the service manager says of the compositor.
const BEGINNING: &[u8] = b"MESSAGE=writing the report";
const COMPOSITOR_STARTING: &[u8] = b"MESSAGE=Starting Hearth compositor";

/// What the kernel says first and the service manager says last, so that the journal on the
/// drive is that of the whole start.
const FIRST_MESSAGE: &[u8] = b"MESSAGE=Linux version ";
const LAST_MESSAGE: &[u8] = b"MESSAGE=Stopping Hearth session";

/// The tests with the player: the picture, each speaker, the vibration and the
/// controls.
const TESTS: usize = 23;
/// Seconds that they wait at least when nobody answers.
const UNANSWERED: i64 = 100;

/// Checks the reports of a drive that was started once, copied into `reports`, on a machine
/// with this identity.
pub fn check(reports: &Path, dmi: Option<&Dmi>) -> Result<()> {
    let folders = fs::read_dir(reports)
        .and_then(Iterator::collect::<std::io::Result<Vec<_>>>)
        .with_context(|| format!("failed to list {}", reports.display()))?;
    let [folder] = folders.as_slice() else {
        anyhow::bail!("the drive holds {} reports of one start", folders.len());
    };
    let read = |name: &str| {
        let path = folder.path().join(name);
        fs::read(&path).with_context(|| format!("failed to read {}", path.display()))
    };
    let report = String::from_utf8(read("report.toml")?)?;
    check_summary(&toml::from_str(&report)?, dmi)?;
    let journal = read("journal.export")?;
    for message in [FIRST_MESSAGE, LAST_MESSAGE] {
        ensure!(
            memmem::find(&journal, message).is_some(),
            "the journal of the report lacks {}",
            String::from_utf8_lossy(message)
        );
    }
    let place = |message| memmem::find(&journal, message);
    ensure!(
        matches!(
            (place(BEGINNING), place(COMPOSITOR_STARTING)),
            (Some(report), Some(compositor)) if report < compositor
        ),
        "the report did not begin before the compositor"
    );
    Ok(())
}

/// Checks that the start left no variable of its own in the firmware, whose variables are in the
/// file `vars`.
pub fn check_firmware(vars: &Path) -> Result<()> {
    let output = Command::new("virt-fw-vars")
        .args(["--print", "--input"])
        .arg(vars)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|err| spawn_error("virt-fw-vars", err))?;
    ensure!(
        output.status.success(),
        "`virt-fw-vars` failed with {}",
        output.status
    );
    let variables = String::from_utf8_lossy(&output.stdout);
    ensure!(
        variables.contains("BootOrder"),
        "the firmware's variables cannot be read"
    );
    for variable in ["LoaderSystemToken", "FactoryResetRequest"] {
        ensure!(
            !variables.contains(variable),
            "the firmware keeps {variable}"
        );
    }
    Ok(())
}

fn check_summary(report: &toml::Table, dmi: Option<&Dmi>) -> Result<()> {
    let section = |name: &str| {
        let section = report.get(name).and_then(toml::Value::as_table);
        section.with_context(|| format!("the report has no {name}"))
    };
    let list = |name: &str| {
        let list = report.get(name).and_then(toml::Value::as_array);
        list.map(Vec::as_slice).unwrap_or_default()
    };
    ensure!(
        section("system")?.contains_key("version"),
        "the report does not tell the version"
    );
    if let Some(dmi) = dmi {
        let product = section("machine")?
            .get("product")
            .and_then(toml::Value::as_str);
        ensure!(
            product == Some(&dmi.product_name),
            "the report is on {product:?}"
        );
    }
    let is = |table: &toml::Value, key: &str| {
        table.get(key).and_then(toml::Value::as_bool) == Some(true)
    };
    ensure!(
        list("displays")
            .iter()
            .any(|display| is(display, "connected")
                && display
                    .get("modes")
                    .and_then(toml::Value::as_array)
                    .is_some_and(|modes| !modes.is_empty())),
        "the report has no display"
    );
    ensure!(!list("inputs").is_empty(), "the report has no input device");
    ensure!(
        list("devices")
            .iter()
            .any(|device| device.get("driver").is_some()),
        "the report has no device with a driver"
    );
    let session = section("session")?;
    let active_after = session.get("active_after").and_then(toml::Value::as_table);
    for unit in [COMPOSITOR_UNIT, SHELL_UNIT] {
        ensure!(
            active_after.is_some_and(|units| units.contains_key(unit)),
            "the report does not tell when {unit} was active"
        );
    }
    ensure!(
        session.contains_key("drivers"),
        "the report lacks what the drivers say"
    );
    let tests = session
        .get("tests")
        .context("the report has no tests with the player")?;
    ensure!(
        is(tests, "finished"),
        "the tests with the player did not end"
    );
    let outcomes = tests
        .get("outcomes")
        .and_then(toml::Value::as_array)
        .context("the report has no outcome of the tests with the player")?;
    ensure!(
        outcomes.len() == TESTS,
        "the report lists {} tests with the player",
        outcomes.len()
    );
    let since = |unit: &str| active_after?.get(unit)?.as_integer();
    ensure!(
        since(SHELL_UNIT) >= since(COMPOSITOR_UNIT).map(|started| started + UNANSWERED),
        "the shell did not wait for the tests"
    );
    // The guest has no player, and the controller of a handheld twin has no motors.
    for outcome in outcomes {
        let text = |key: &str| outcome.get(key).and_then(toml::Value::as_str);
        ensure!(
            text("verdict") == Some("blocked")
                || (text("test"), text("verdict")) == (Some("vibration"), Some("not-applicable")),
            "a test that nobody answered is told as {outcome}"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUMMARY: &str = r#"
        [system]
        version = "0.1.0"
        [machine]
        product = "Jupiter"
        [[displays]]
        connected = true
        modes = ["800x1280"]
        [[inputs]]
        id = "0003:045e:028e:0110"
        [[devices]]
        driver = "virtio-pci"
        [session]
        [session.active_after]
        "hearth-compositor.service" = 16
        "hearth-shell.service" = 176
        [session.drivers]
        [session.tests]
        finished = true
    "#;

    /// `SUMMARY` with every test, none answered.
    fn summary() -> String {
        let blocked = "[[session.tests.outcomes]]\n        verdict = \"blocked\"\n        ";
        format!("{SUMMARY}{}", blocked.repeat(TESTS))
    }

    fn jupiter() -> Dmi {
        Dmi {
            sys_vendor: "Valve".to_owned(),
            product_name: "Jupiter".to_owned(),
            product_version: "1".to_owned(),
            board_vendor: "Valve".to_owned(),
            board_name: "Jupiter".to_owned(),
        }
    }

    fn write(reports: &Path, summary: &str, journal: &str) -> Result<()> {
        let folder = reports.join("001-jupiter");
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("report.toml"), summary)?;
        fs::write(folder.join("journal.export"), journal)?;
        Ok(())
    }

    #[test]
    fn a_whole_report_passes() -> Result<()> {
        let reports = tempfile::tempdir()?;
        assert!(check(reports.path(), None).is_err());
        let journal = "MESSAGE=Linux version 7\n\nMESSAGE=writing the report\n\n\
                       MESSAGE=Starting Hearth compositor...\n\nMESSAGE=Stopping Hearth session on tty1...\n";
        write(reports.path(), &summary(), journal)?;
        check(reports.path(), Some(&jupiter()))?;
        write(reports.path(), &summary(), "MESSAGE=Linux version 7\n")?;
        assert!(check(reports.path(), None).is_err());
        write(reports.path(), &summary(), journal)?;
        fs::create_dir(reports.path().join("002-jupiter"))?;
        assert!(check(reports.path(), None).is_err());
        Ok(())
    }

    #[test]
    fn a_shell_that_did_not_wait_for_the_tests_fails() -> Result<()> {
        let report = toml::from_str(&summary().replace("= 176", "= 21"))?;
        assert!(check_summary(&report, None).is_err());
        Ok(())
    }

    #[test]
    fn only_the_vibration_can_be_not_applicable() -> Result<()> {
        for (test, passes) in [("vibration", true), ("sound", false)] {
            let told = format!("test = \"{test}\"\n        verdict = \"not-applicable\"");
            let report = toml::from_str(&summary().replacen("verdict = \"blocked\"", &told, 1))?;
            assert_eq!(check_summary(&report, None).is_ok(), passes, "{test}");
        }
        Ok(())
    }

    #[test]
    fn a_report_with_a_gap_fails() -> Result<()> {
        for gap in [
            "version = \"0.1.0\"",
            "product = \"Jupiter\"",
            "connected = true",
            "modes = [\"800x1280\"]",
            "[[inputs]]\n        id = \"0003:045e:028e:0110\"",
            "driver = \"virtio-pci\"",
            "\"hearth-shell.service\" = 176",
            "[session.drivers]",
            "finished = true",
            "[[session.tests.outcomes]]\n        verdict = \"blocked\"\n",
            "verdict = \"blocked\"",
        ] {
            let whole = summary();
            assert!(whole.contains(gap), "{gap}");
            let report = toml::from_str(&whole.replacen(gap, "", 1))?;
            assert!(check_summary(&report, Some(&jupiter())).is_err(), "{gap}");
        }
        Ok(())
    }
}
