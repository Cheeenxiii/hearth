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
use tracing::{error, info};
use zbus::Connection;

use crate::{bus, logind, system_units};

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
const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// A disk of the console that the installer may erase.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Disk {
    /// The kernel's name of it, such as `nvme0n1`.
    pub name: String,
    pub model: Option<String>,
    /// In bytes.
    pub size: u64,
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

/// Installs the system on each disk that `disks` brings, until their channel
/// closes. `directory` is [`DIRECTORY`] but in tests.
pub async fn serve(
    directory: PathBuf,
    disks: async_channel::Receiver<Disk>,
    report: impl Fn(Report),
) {
    let progress = directory.join(PROGRESS);
    while let Ok(disk) = disks.recv().await {
        info!(disk = disk.name, "installing");
        let installed = async {
            // Writing takes as long as the disk does.
            let bus = bus::system_waiting(None).await?;
            let _awake = logind::stay_awake(&bus, "Install the system").await;
            let copied = |percent| report(Report::Progress(percent));
            install(&bus, &disk, &progress, copied).await
        };
        report(match installed.await {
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

/// Erases `disk` and writes the system to it. Reports how far it is, in
/// percent, as `progress` tells, but not the end.
async fn install(
    bus: &Connection,
    disk: &Disk,
    progress: &Path,
    report: impl Fn(u8),
) -> Result<(), system_units::Error> {
    let unit = format!("hearth-install@{}.service", disk.name);
    let follow = follow(progress, report);
    match future::select(pin!(system_units::run(bus, &unit)), pin!(follow)).await {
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
    use std::cell::RefCell;

    use async_io::block_on;
    use hearth_test_inputplumber::SystemBus;
    use zbus::OwnedObjectPath;
    use zbus::connection::Builder;
    use zbus::object_server::SignalEmitter;

    use super::*;

    const DEFINITIONS: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../image/mkosi.extra/usr/lib/hearth/install.repart.d"
    );

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// systemd's manager, whose unit writes to `progress`, then ends as
    /// `result`.
    struct FakeManager {
        progress: PathBuf,
        result: &'static str,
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
                    .name("org.freedesktop.systemd1")
                    .serve_at("/org/freedesktop/systemd1", manager)
                    .build()
                    .await?;
                let console = Builder::address(bus.address()).build().await?;
                let disk = Disk {
                    name: "nvme0n1".into(),
                    model: None,
                    size: 512,
                };
                let report = |percent| reports.borrow_mut().push(percent);
                zbus::Result::Ok(install(&console, &disk, &progress, report).await)
            })?;
            assert_eq!(ended.is_ok(), result == "done");
            assert_eq!(*reports.borrow(), [30, 100]);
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
