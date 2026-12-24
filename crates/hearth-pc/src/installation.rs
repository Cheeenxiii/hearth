//! An installer run to its end, unattended
//! ([ADR 0054](../../../docs/adr/0054-installers-of-windows-games.md)).
//!
//! What it writes is staged: a failure needs no care, and the service manager
//! may kill the engine at any time.

use std::fs::File;
use std::path::Path;
use std::process::{Child, ExitStatus};
use std::thread;
use std::time::Duration;

use anyhow::{Context as _, ensure};
use clap::ValueEnum;
use hearth_engine::unit::{cache_directory, notify_progress, runtime_directory};
use hearth_program::child::{spawn, wait_within};
use hearth_program::layers::{Scratch, sync_file_system};
use hearth_program::{Exit, Failure, StatusContext as _, namespace};

use crate::Install;
use crate::environment::Environment;
use crate::layers::{Layers, finish_setup};
use crate::progress::{Activity, Reading};
use crate::proton::{Proton, Server};

/// The installer failed, or waits for a player who cannot answer it.
const REFUSED: u8 = 3;

/// Time a step of Proton or Wine around the installer may take. Each takes
/// seconds, but a game that runs meanwhile may leave it little of the machine.
const STEP_TIMEOUT: Duration = Duration::from_secs(1800);

/// How often the installer is looked at.
const POLL_INTERVAL: Duration = Duration::from_millis(500);

/// Where Wine reads which driver draws its windows.
const DRIVERS_KEY: &str = r"HKCU\Software\Wine\Drivers";

/// The status of `msiexec` for a success that asks for a restart, 3010, as
/// Linux gives it.
const RESTART_ASKED: i32 = 3010 & 0xff;

/// The tools whose installers can be asked for silence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum InstallerKind {
    Nsis,
    Inno,
    Msi,
}

impl InstallerKind {
    /// The command line, for Windows, that runs `installer` unattended.
    fn command(self, installer: &Path) -> anyhow::Result<Vec<String>> {
        let installer = windows_path(installer)?;
        let (before, after): (&[&str], &[&str]) = match self {
            InstallerKind::Nsis => (&[], &["/S"]),
            InstallerKind::Inno => (
                &[],
                &["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"],
            ),
            InstallerKind::Msi => (&["msiexec", "/i"], &["/qn", "/norestart"]),
        };
        Ok(before
            .iter()
            .copied()
            .chain([installer.as_str()])
            .chain(after.iter().copied())
            .map(str::to_owned)
            .collect())
    }

    fn succeeded(self, status: ExitStatus) -> bool {
        status.success() || self == InstallerKind::Msi && status.code() == Some(RESTART_ASKED)
    }
}

/// `path` as Windows programs see it, on the drive that is the whole system.
fn windows_path(path: &Path) -> anyhow::Result<String> {
    let path = path.to_str().context("the installer's path is not UTF-8")?;
    Ok(format!("Z:{}", path.replace('/', r"\")))
}

pub fn run(install: &Install) -> Result<u8, Failure> {
    namespace::enter().status(Exit::FAILURE)?;
    File::open(&install.installer)
        .with_context(|| format!("cannot read {}", install.installer.display()))
        .status(Exit::CONTENT)?;
    let command = install
        .kind
        .command(&install.installer)
        .status(Exit::CONTENT)?;
    let status = install_with(install, &command).status(Exit::FAILURE)?;
    match status {
        Some(status) if install.kind.succeeded(status) => {
            tracing::info!("installed");
            Ok(0)
        }
        Some(status) => {
            tracing::warn!(%status, "the installer failed");
            Ok(REFUSED)
        }
        None => {
            tracing::warn!("the installer waits for an answer");
            Ok(REFUSED)
        }
    }
}

/// Runs the installer over the environment: how it ended, or `None` if it was
/// ended because it did nothing.
fn install_with(install: &Install, command: &[String]) -> anyhow::Result<Option<ExitStatus>> {
    let cache = cache_directory().context("CACHE_DIRECTORY is not set")?;
    let unit = runtime_directory()?;
    let name = unit
        .file_name()
        .and_then(|name| name.to_str())
        .context("RUNTIME_DIRECTORY has no name")?;
    let scratch = Scratch::create(&cache, name)?;
    let proton = Proton::new(&install.proton);
    let environment = Environment::of(&proton, &cache)?;
    environment.ensure(&proton, scratch.path(), STEP_TIMEOUT)?;

    let staging = File::open(&install.staging_dir)?;
    let reading = Reading::of(&install.installer)?;
    let layers = Layers::mount_setup(&environment, &install.staging_dir, &scratch, &cache)?;
    let data = layers.data();
    let end = || {
        let status = wait_within(spawn(&mut proton.server(data, Server::Kill))?, STEP_TIMEOUT)?;
        tracing::debug!(%status, "the Windows programs were ended");
        wait(spawn(&mut proton.server(data, Server::Wait))?)
    };
    // The driver is chosen when the environment starts.
    let set_driver = |arguments: &[&str]| {
        wait(spawn(
            proton
                .run_without_display(data)
                .args(["reg", arguments[0], DRIVERS_KEY, "/v", "Graphics", "/f"])
                .args(&arguments[1..]),
        )?)?;
        end()
    };
    set_driver(&["add", "/d", "null"])?;
    let mut installer = spawn(proton.run_without_display(data).args(command))?;
    let status = watch(&mut installer, reading)?;
    end()?;
    set_driver(&["delete"])?;
    layers.unmount()?;
    scratch.remove()?;
    finish_setup(&install.staging_dir)?;
    sync_file_system(&staging)?;
    Ok(status)
}

fn wait(child: Child) -> anyhow::Result<()> {
    let status = wait_within(child, STEP_TIMEOUT)?;
    ensure!(status.success(), "a program of Wine failed: {status}");
    Ok(())
}

/// Waits for the installer and reports how far it has read its files: how it
/// ended, or `None` once it does nothing.
fn watch(installer: &mut Child, mut reading: Reading) -> anyhow::Result<Option<ExitStatus>> {
    let mut activity = Activity::new();
    loop {
        if let Some(status) = installer.try_wait()? {
            return Ok(Some(status));
        }
        let advanced = reading.advance();
        if advanced {
            notify_progress(reading.thousandths());
        }
        if activity.has_stopped(advanced) {
            return Ok(None);
        }
        thread::sleep(POLL_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_installer_is_asked_for_silence_in_its_own_way() -> anyhow::Result<()> {
        let installer = Path::new("/run/media/Setup Quest.exe");
        assert_eq!(
            InstallerKind::Nsis.command(installer)?,
            [r"Z:\run\media\Setup Quest.exe", "/S"]
        );
        assert_eq!(
            InstallerKind::Msi.command(Path::new("/quest.msi"))?,
            ["msiexec", "/i", r"Z:\quest.msi", "/qn", "/norestart"]
        );
        Ok(())
    }
}
