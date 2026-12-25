//! An installer run to its end, unattended
//! ([ADR 0054](../../../docs/adr/0054-installers-of-windows-games.md)), or on a
//! display, where the player answers it
//! ([ADR 0056](../../../docs/adr/0056-a-pointer-moved-by-the-controller.md)).
//!
//! What it writes is staged: a failure needs no care, and the service manager
//! may kill the engine at any time.

use std::env;
use std::fs::File;
use std::path::Path;
use std::process::{Child, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, ensure};
use clap::ValueEnum;
use hearth_engine::unit::{cache_directory, notify_progress, runtime_directory};
use hearth_program::child::{spawn, wait_within};
use hearth_program::layers::{Scratch, sync_file_system};
use hearth_program::{Exit, Failure, StatusContext as _, namespace};

use crate::Install;
use crate::environment::Environment;
use crate::layers::{Layers, finish_setup};
use crate::progress::{Activity, Reading, notes_shortcuts};
use crate::proton::{Proton, Server, prefix};
use crate::registry::{Changes, Programs, Snapshot};

/// The installer failed.
const FAILED: u8 = 3;

/// The installer waits for a player who cannot answer it.
const ASKS: u8 = 5;

/// Time a step of Proton or Wine around the installer may take. Each takes
/// seconds, but a game that runs meanwhile may leave it little of the machine.
const STEP_TIMEOUT: Duration = Duration::from_secs(1800);

/// How often the installer is looked at.
const POLL_INTERVAL: Duration = Duration::from_millis(500);

/// Between two looks at whether shortcuts are being noted.
const SHORTCUT_INTERVAL: Duration = Duration::from_millis(50);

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
    /// The command line, for Windows, that runs `installer`.
    fn command(self, installer: &Path, audience: Audience) -> anyhow::Result<Vec<String>> {
        let installer = windows_path(installer)?;
        let before: &[&str] = match self {
            InstallerKind::Nsis | InstallerKind::Inno => &[],
            InstallerKind::Msi => &["msiexec", "/i"],
        };
        let after: &[&str] = match (self, audience) {
            (InstallerKind::Nsis, Audience::Nobody) => &["/S"],
            (InstallerKind::Nsis, Audience::Player) => &[],
            (InstallerKind::Inno, Audience::Nobody) => {
                &["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"]
            }
            (InstallerKind::Inno, Audience::Player) => &["/NORESTART", "/SP-"],
            (InstallerKind::Msi, Audience::Nobody) => &["/qn", "/norestart"],
            (InstallerKind::Msi, Audience::Player) => &["/norestart"],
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

/// Who sees the installer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Audience {
    Nobody,
    /// A player, on the display of the unit.
    Player,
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
    let audience = match env::var_os("WAYLAND_DISPLAY") {
        Some(_) => Audience::Player,
        None => Audience::Nobody,
    };
    let command = install
        .kind
        .command(&install.installer, audience)
        .status(Exit::CONTENT)?;
    let status = install_with(install, &command, audience).status(Exit::FAILURE)?;
    match status {
        Some(status) if install.kind.succeeded(status) => {
            tracing::info!("installed");
            Ok(0)
        }
        Some(status) => {
            tracing::warn!(%status, "the installer failed");
            Ok(FAILED)
        }
        None => {
            tracing::warn!("the installer waits for an answer");
            Ok(ASKS)
        }
    }
}

/// Runs the installer over the environment: how it ended, or `None` if it was
/// ended because it did nothing for nobody to see.
fn install_with(
    install: &Install,
    command: &[String],
    audience: Audience,
) -> anyhow::Result<Option<ExitStatus>> {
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
    let system = Snapshot::read(&prefix(environment.path()))?;
    let game = install.content_dir.as_deref();
    let mut changes = game.map(Changes::of_game).transpose()?;
    let layers = Layers::mount_setup(&environment, game, &install.staging_dir, &scratch, &cache)?;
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
    let registry = || Snapshot::read(&prefix(data));
    let (status, before, after) = match audience {
        Audience::Nobody => {
            set_driver(&["add", "/d", "null"])?;
            let before = registry()?;
            let mut installer = spawn(proton.run_without_display(data).args(command))?;
            let status = watch(&mut installer, reading)?;
            wait_for_shortcuts();
            end()?;
            let after = registry()?;
            set_driver(&["delete"])?;
            (status, before, after)
        }
        Audience::Player => {
            // What a newer Proton refreshes when it starts is not the
            // installer's work.
            if game.is_some() {
                wait(spawn(
                    proton
                        .run_without_display(data)
                        .args(["reg", "query", "HKCU"]),
                )?)?;
                end()?;
            }
            let before = registry()?;
            let mut installer = spawn(proton.run_prepared(data).args(command))?;
            let status = installer.wait()?;
            wait_for_shortcuts();
            end()?;
            (Some(status), before, registry()?)
        }
    };
    let programs = Programs::registered(&after, &system, &prefix(data));
    layers.unmount()?;
    scratch.remove()?;
    programs.write(&install.staging_dir)?;
    let setup = finish_setup(&install.staging_dir)?;
    if let Some(changes) = &mut changes {
        changes.add(&before, &after);
        changes.write_with_game(&setup)?;
    }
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

/// Waits until the installer's shortcuts are noted, which goes on after it has
/// ended: the library finds the game and its title there.
fn wait_for_shortcuts() {
    let start = Instant::now();
    while notes_shortcuts() {
        if start.elapsed() > STEP_TIMEOUT {
            tracing::warn!("a shortcut is still not noted");
            return;
        }
        thread::sleep(SHORTCUT_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_installer_is_asked_for_silence_in_its_own_way() -> anyhow::Result<()> {
        let installer = Path::new("/run/media/Setup Quest.exe");
        assert_eq!(
            InstallerKind::Nsis.command(installer, Audience::Nobody)?,
            [r"Z:\run\media\Setup Quest.exe", "/S"]
        );
        assert_eq!(
            InstallerKind::Msi.command(Path::new("/quest.msi"), Audience::Nobody)?,
            ["msiexec", "/i", r"Z:\quest.msi", "/qn", "/norestart"]
        );
        Ok(())
    }
}
