//! The installation of the system on an internal disk, which systemd-repart
//! writes in a unit of the system (`docs/design/lifecycle.md`,
//! "Installation", `docs/adr/0028-updates-and-installation-by-systemd.md`).

use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::time::{Duration, SystemTime};
use std::{fs, io};

use async_io::Timer;
use futures_util::future::{self, Either};
use serde::Deserialize;
use tracing::{error, info, warn};
use zbus::Connection;

use crate::logind;
use hearth_system::bus::RECONNECT_AFTER;
use hearth_system::{bus, system_units};

/// What the installer shares with `hearth-install@.service`.
pub const DIRECTORY: &str = "/run/hearth-install";
pub const KERNEL_COMMAND_LINE: &str = "/proc/cmdline";
/// In the directory: the progress that systemd-repart reports, one JSON text
/// after another.
const PROGRESS: &str = "progress";
/// In the directory: what the installed system starts with, among which the
/// record of the first boot.
const FIRST_BOOT_RECORD: &str = "state/first-boot.toml";
/// The start of a JSON text in a sequence of them (RFC 7464).
const RECORD_SEPARATOR: u8 = 0x1E;
/// The definition of the partition that takes nearly all of the time.
const SYSTEM_PARTITION: &str = "11-usr-a.conf";
/// The unit that installs the system on a disk: this, the disk's name, then
/// [`UNIT_SUFFIX`].
const UNIT_PREFIX: &str = "hearth-install@";
const UNIT_SUFFIX: &str = ".service";
const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// A disk of the console that the installer may erase.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Disk {
    /// The kernel's name of it, such as `nvme0n1`.
    pub name: String,
    pub model: Option<String>,
    /// In bytes.
    pub size: u64,
    /// The name that udisks2 gives its drive, by model and serial number: another disk may
    /// take the kernel's.
    pub drive: String,
}

/// Whether the console started from the installation medium, which offers
/// nothing but to install the system, as its `kernel_command_line` tells.
pub fn is_offered(kernel_command_line: &Path) -> io::Result<bool> {
    fs::read_to_string(kernel_command_line).map(|line| asks_to_install(&line))
}

/// Where to record the first boot for the installed system, in `directory`.
pub fn first_boot_record(directory: &Path) -> PathBuf {
    directory.join(FIRST_BOOT_RECORD)
}

fn asks_to_install(kernel_command_line: &str) -> bool {
    kernel_command_line
        .split_ascii_whitespace()
        .any(|word| word == "hearth.installer")
}

/// What an earlier shell left of an installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Nothing,
    /// The system is being written to the disk of this name.
    UnderWay(String),
    Installed,
}

/// Asks systemd, which keeps the unit once it has succeeded, what an earlier
/// shell left.
pub async fn found() -> Found {
    let found = async { find(&bus::system().await?).await };
    found.await.unwrap_or_else(|error| {
        error!(%error, "cannot tell whether an installation is under way");
        Found::Nothing
    })
}

async fn find(bus: &Connection) -> zbus::Result<Found> {
    let units = system_units::started(bus, &unit("*")).await?;
    let under_way = units
        .iter()
        .filter(|(_, state)| state == "activating")
        .find_map(|(name, _)| name.strip_prefix(UNIT_PREFIX)?.strip_suffix(UNIT_SUFFIX));
    Ok(match under_way {
        Some(disk) => Found::UnderWay(disk.to_owned()),
        None if units.is_empty() => Found::Nothing,
        None => Found::Installed,
    })
}

fn unit(disk: &str) -> String {
    format!("{UNIT_PREFIX}{disk}{UNIT_SUFFIX}")
}

/// How an installation goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Report {
    /// This much of the system is copied, in percent.
    Progress(u8),
    Installed,
    Failed,
}

/// What systemd-repart tells of its work.
#[derive(Deserialize)]
struct Progress {
    /// The path of the definition of a partition.
    object: Option<String>,
    /// In percent, of a partition being copied.
    progress: Option<u8>,
}

/// Installs the system on each disk that `disks` brings the name of, until
/// their channel closes. `directory` is [`DIRECTORY`] but in tests.
pub async fn serve(
    directory: PathBuf,
    disks: async_channel::Receiver<String>,
    report: impl Fn(Report),
) {
    let progress = directory.join(PROGRESS);
    while let Ok(disk) = disks.recv().await {
        info!(disk, "installing");
        // Writing takes as long as the disk does.
        let connect = || bus::system_waiting(None);
        let copied = |percent| report(Report::Progress(percent));
        let installed = install(connect, &disk, &progress, copied).await;
        report(match installed {
            Ok(()) => {
                info!("installed");
                Report::Installed
            }
            Err(error) => {
                error!(%error, "cannot install");
                Report::Failed
            }
        });
    }
}

/// Erases the disk named `disk` and writes the system to it, or goes on with
/// the installation there that an earlier shell started. Reports how far it is,
/// in percent, as `progress` tells, but not the end.
async fn install(
    connect: impl AsyncFn() -> zbus::Result<Connection>,
    disk: &str,
    progress: &Path,
    report: impl Fn(u8),
) -> Result<(), system_units::Error> {
    let run = async {
        let mut bus = connect().await?;
        let mut lost = false;
        loop {
            let _awake = logind::stay_awake(&bus).await;
            match system_units::run(&bus, &unit(disk)).await {
                Err(system_units::Error::Lost) => {
                    warn!("the bus went away: still installing");
                    lost = true;
                }
                // systemd may come back to the bus after the shell does.
                Err(system_units::Error::Bus(error)) if lost => {
                    warn!(%error, "systemd does not answer: still installing");
                }
                ended => return ended,
            }
            bus = loop {
                Timer::after(RECONNECT_AFTER).await;
                if let Ok(bus) = connect().await {
                    break bus;
                }
            };
        }
    };
    match future::select(pin!(run), pin!(follow(progress, report))).await {
        Either::Left((result, _)) => result,
        Either::Right((never, _)) => match never {},
    }
}

/// Reports what `progress` tells from now on: until the unit starts, it holds
/// what an attempt before left.
async fn follow(progress: &Path, report: impl Fn(u8)) -> Infallible {
    let before = modified(progress);
    let mut reported = None;
    loop {
        Timer::after(POLL_INTERVAL).await;
        if modified(progress) == before {
            continue;
        }
        let copied = fs::read(progress).ok().and_then(|texts| copied(&texts));
        if let Some(percent) = copied
            && copied > reported
        {
            reported = copied;
            report(percent);
        }
    }
}

fn modified(file: &Path) -> Option<SystemTime> {
    let metadata = fs::metadata(file).and_then(|metadata| metadata.modified());
    metadata.ok()
}

/// How much of the system is copied, in percent, as the last text about it
/// tells. The last text of all may be cut short.
fn copied(texts: &[u8]) -> Option<u8> {
    texts
        .split(|&byte| byte == RECORD_SEPARATOR)
        .rev()
        .filter_map(|text| serde_json::from_slice::<Progress>(text).ok())
        .find(|progress| {
            let object = progress.object.as_deref().map(Path::new);
            object.is_some_and(|object| object.ends_with(SYSTEM_PARTITION))
                && progress.progress.is_some()
        })?
        .progress
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use async_io::block_on;
    use hearth_test_inputplumber::SystemBus;
    use zbus::OwnedObjectPath;
    use zbus::connection::Builder;
    use zbus::object_server::SignalEmitter;

    use super::*;
    use hearth_system::system_units::Listed;

    const DEFINITIONS: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../image/mkosi.extra/usr/lib/hearth/install.repart.d"
    );

    const SYSTEMD: &str = "org.freedesktop.systemd1";

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// systemd's manager, whose unit writes to `progress`, then ends as
    /// `result`.
    struct FakeManager {
        progress: PathBuf,
        result: &'static str,
    }

    /// systemd's manager, with the units that it lists.
    struct Listing(&'static [(&'static str, &'static str)]);

    #[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
    impl Listing {
        fn list_units_by_patterns(
            &self,
            states: Vec<String>,
            patterns: Vec<String>,
        ) -> zbus::fdo::Result<Vec<Listed>> {
            assert_eq!(patterns, ["hearth-install@*.service"]);
            let listed = |&&(_, state): &&(&str, &str)| states.iter().any(|asked| asked == state);
            let path = OwnedObjectPath::try_from("/unit")
                .map_err(|error| zbus::fdo::Error::InvalidArgs(error.to_string()))?;
            let unit = |&(name, state): &(&str, &str)| {
                let empty = String::new;
                (
                    name.into(),
                    empty(),
                    "loaded".into(),
                    state.into(),
                    empty(),
                    empty(),
                    path.clone(),
                    0,
                    empty(),
                    path.clone(),
                )
            };
            Ok(self.0.iter().filter(listed).map(unit).collect())
        }
    }

    #[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
    impl FakeManager {
        fn subscribe(&self) {}

        async fn start_unit(
            &self,
            name: String,
            _mode: &str,
            #[zbus(connection)] bus: &Connection,
        ) -> zbus::fdo::Result<OwnedObjectPath> {
            let job = OwnedObjectPath::try_from("/org/freedesktop/systemd1/job/7")
                .map_err(|error| zbus::fdo::Error::InvalidArgs(error.to_string()))?;
            let (bus, progress, ended) = (bus.clone(), self.progress.clone(), job.clone());
            let result = self.result;
            std::thread::spawn(move || {
                block_on(async {
                    for percent in [30, 100] {
                        fs::write(&progress, texts(percent))?;
                        Timer::after(3 * POLL_INTERVAL).await;
                    }
                    let emitter = SignalEmitter::new(&bus, "/org/freedesktop/systemd1")?;
                    Self::job_removed(&emitter, 7, ended, name, result.into()).await
                })
            });
            Ok(job)
        }

        #[zbus(signal)]
        async fn job_removed(
            emitter: &SignalEmitter<'_>,
            id: u32,
            job: OwnedObjectPath,
            unit: String,
            result: String,
        ) -> zbus::Result<()>;
    }

    /// What `varlinkctl` writes once `percent` of the system is copied.
    fn texts(percent: u8) -> String {
        format!(
            "\u{1e}{{\"phase\":\"wiping-disk\"}}\n\
             \u{1e}{{\"phase\":\"copying-partition\",\"object\":\"/usr/lib/hearth/install.repart.d/10-usr-verity-a.conf\",\"progress\":77}}\n\
             \u{1e}{{\"phase\":\"copying-partition\",\"object\":\"/usr/lib/hearth/install.repart.d/11-usr-a.conf\"}}\n\
             \u{1e}{{\"phase\":\"copying-partition\",\"object\":\"/usr/lib/hearth/install.repart.d/11-usr-a.conf\",\"progress\":{percent}}}\n\
             \u{1e}{{\"phase\":\"formatting-partition\",\"object\":\"/usr/lib/hearth/install.repart.d/30-root.conf\"}}\n\
             \u{1e}{{\"phase\":\"writ"
        )
    }

    #[test]
    fn an_installation_reports_what_is_copied_then_how_it_ended() -> TestResult {
        for result in ["done", "failed"] {
            let dir = tempfile::tempdir()?;
            let progress = dir.path().join("progress");
            // Of an attempt before.
            fs::write(&progress, texts(60))?;
            let bus = SystemBus::start(dir.path())?;
            let reports = RefCell::new(Vec::new());
            let ended = block_on(async {
                let manager = FakeManager {
                    progress: progress.clone(),
                    result,
                };
                let _systemd = Builder::address(bus.address())
                    .name(SYSTEMD)
                    .serve_at("/org/freedesktop/systemd1", manager)
                    .build()
                    .await?;
                let console = Builder::address(bus.address()).build().await?;
                let connect = async || Ok(console.clone());
                let report = |percent| reports.borrow_mut().push(percent);
                zbus::Result::Ok(install(connect, "nvme0n1", &progress, report).await)
            })?;
            assert_eq!(ended.is_ok(), result == "done");
            assert_eq!(*reports.borrow(), [30, 100]);
        }
        Ok(())
    }

    #[test]
    fn an_installation_goes_on_after_the_bus_went_away() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let ended = block_on(async {
            let manager = FakeManager {
                progress: dir.path().join("progress"),
                result: "done",
            };
            let systemd = Builder::address(bus.address())
                .name(SYSTEMD)
                .serve_at("/org/freedesktop/systemd1", manager)
                .build()
                .await?;
            let connections = Cell::new(0);
            let connect = async || {
                let console = Builder::address(bus.address()).build().await?;
                match connections.replace(connections.get() + 1) {
                    0 => {
                        let lost = console.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(POLL_INTERVAL);
                            block_on(lost.close())
                        });
                    }
                    // systemd comes back after the shell.
                    1 => {
                        systemd.release_name(SYSTEMD).await?;
                    }
                    _ => systemd.request_name(SYSTEMD).await?,
                }
                Ok(console)
            };
            let progress = dir.path().join("progress");
            let ended = install(connect, "nvme0n1", &progress, |_| ()).await;
            zbus::Result::Ok((ended, connections.get()))
        })?;
        assert!(matches!(ended, (Ok(()), 3)), "{ended:?}");
        Ok(())
    }

    #[test]
    fn a_new_shell_finds_what_an_earlier_one_started() -> TestResult {
        const NVME: &str = "hearth-install@nvme0n1.service";
        const SDA: &str = "hearth-install@sda.service";
        let cases: [(&[_], _); 4] = [
            (&[], Found::Nothing),
            (&[(SDA, "failed")], Found::Nothing),
            (&[(SDA, "active")], Found::Installed),
            (
                &[(SDA, "failed"), (NVME, "activating")],
                Found::UnderWay("nvme0n1".into()),
            ),
        ];
        for (units, expected) in cases {
            let dir = tempfile::tempdir()?;
            let bus = SystemBus::start(dir.path())?;
            let found = block_on(async {
                let _systemd = Builder::address(bus.address())
                    .name(SYSTEMD)
                    .serve_at("/org/freedesktop/systemd1", Listing(units))
                    .build()
                    .await?;
                find(&Builder::address(bus.address()).build().await?).await
            })?;
            assert_eq!(found, expected);
        }
        Ok(())
    }

    #[test]
    fn only_its_medium_offers_the_installation() {
        assert!(asks_to_install("quiet splash hearth.installer\n"));
        assert!(!asks_to_install("quiet hearth.installer.log=1 splash\n"));
    }

    #[test]
    fn the_partition_followed_is_the_one_the_image_defines() -> TestResult {
        let definition = fs::read_to_string(Path::new(DEFINITIONS).join(SYSTEM_PARTITION))?;
        assert!(definition.contains("Type=usr\n"));
        assert!(definition.contains("CopyBlocks=auto\n"));
        Ok(())
    }
}
