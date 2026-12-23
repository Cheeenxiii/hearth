//! Updates of the system from a USB drive, which systemd-sysupdate checks and
//! writes (`docs/design/lifecycle.md`, "Update",
//! `docs/adr/0028-updates-and-installation-by-systemd.md`).

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::time::Duration;
use std::{fs, io, thread};

use async_io::{Timer, block_on};
use blocking::unblock;
use futures_util::future::{self, Either};
use futures_util::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use tracing::{error, info, warn};
use zbus::proxy::OwnerChangedStream;
use zbus::{Connection, OwnedFd, OwnedObjectPath, proxy};

use crate::about::About;
use crate::drives::DriveId;
use crate::logind::{self, Inhibit};
use crate::{bus, files, system_units};

/// Where the transfers of the image look for updates.
pub const SOURCE: &str = "/run/hearth/update";
/// The file that makes a directory one of updates: the list of the others,
/// signed.
const MANIFEST: &str = "SHA256SUMS";
/// How the names of the other files start; an unrelated drive may hold a
/// signed list too.
const FILES: &str = "hearth_";
/// The longest that a drive is looked at: one that does not answer holds back
/// the others no longer.
const LOOK_TIMEOUT: Duration = Duration::from_secs(60);
const BOOT_ID: &str = "/proc/sys/kernel/random/boot_id";
/// Frees the slot that is not running, unless its version waits for a restart.
const PREPARE: &str = "hearth-update-prepare.service";
/// The target that is the system itself, by its class.
const HOST: &str = "host";
/// Asks sysupdate for what is on the console, without the drive.
const OFFLINE: u64 = 1;
/// The error of a file that is not what the signed list says, or of a list
/// that its signature does not match.
const EBADMSG: i32 = 74;
const EBADMSG_NAME: &str = "System.Error.EBADMSG";

#[proxy(
    interface = "org.freedesktop.sysupdate1.Manager",
    default_service = "org.freedesktop.sysupdate1",
    default_path = "/org/freedesktop/sysupdate1"
)]
trait Manager {
    /// The class, the name and the object of each.
    fn list_targets(&self) -> zbus::Result<Vec<(String, String, OwnedObjectPath)>>;

    /// The number, the type, the progress and the object of each.
    fn list_jobs(&self) -> zbus::Result<Vec<(u64, String, u32, OwnedObjectPath)>>;

    /// A job ended: 0, or an exit status or a negated errno.
    #[zbus(signal)]
    fn job_removed(&self, id: u64, job: OwnedObjectPath, status: i32) -> zbus::Result<()>;
}

#[proxy(
    interface = "org.freedesktop.sysupdate1.Target",
    default_service = "org.freedesktop.sysupdate1"
)]
trait Target {
    /// The version newer than those installed; empty without one.
    fn check_new(&self) -> zbus::Result<String>;

    /// What is known of a version, as JSON.
    fn describe(&self, version: &str, flags: u64) -> zbus::Result<String>;

    /// Writes the newest version, or the one named, to the free slot: its
    /// version and its job.
    fn acquire(&self, version: &str, flags: u64) -> zbus::Result<(String, u64, OwnedObjectPath)>;

    /// Has a version acquired start at the next boot.
    fn install(&self, version: &str, flags: u64) -> zbus::Result<(String, u64, OwnedObjectPath)>;
}

#[proxy(
    interface = "org.freedesktop.sysupdate1.Job",
    default_service = "org.freedesktop.sysupdate1"
)]
trait Job {
    /// In percent.
    #[zbus(property)]
    fn progress(&self) -> zbus::Result<u32>;
}

/// What the state machine asks about updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Looks for an update on a drive that was connected.
    Look {
        drive: DriveId,
        mounts: Vec<PathBuf>,
    },
    Apply(Update),
    /// The first screen shows its first frame: the version that runs works.
    Started,
}

/// An update on a USB drive.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Update {
    pub drive: DriveId,
    pub version: String,
    /// The directory that holds it.
    pub source: PathBuf,
}

/// What an update came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// The drive holds an update newer than the version that runs.
    Found(Update),
    /// The drive holds no update for this console.
    NotFound(DriveId),
    /// The drive holds updates that nothing vouches for.
    Untrusted(DriveId),
    /// The version is being written from `source`, this far in percent.
    Applying {
        version: String,
        source: PathBuf,
        progress: u8,
    },
    /// The version starts at the next boot.
    Ready { version: String },
    /// The version that runs is unchanged.
    Stopped(Failure),
    /// The version applied before this boot runs.
    Updated { version: String },
    /// The version applied before this boot did not start.
    RolledBack { version: String },
}

/// Why an update stopped. A drive removed shows as either: what it read of a
/// file is cut short.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Failure {
    Damaged,
    NotWritten,
}

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error(transparent)]
    Bus(#[from] zbus::Error),
    #[error("cannot free the slot: {0}")]
    Prepare(#[from] system_units::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("systemd-sysupdate has no target for the system")]
    NoTarget,
    #[error("systemd-sysupdate ended with {0}")]
    Job(i32),
    #[error("systemd-sysupdate stopped")]
    Lost,
    #[error("the drive does not answer")]
    NoAnswer,
    #[error("the version is not written whole")]
    Unfinished,
    #[error("unexpected description of a version: {0}")]
    Description(#[from] serde_json::Error),
}

impl Error {
    fn is_damage(&self) -> bool {
        match self {
            Self::Job(status) => *status == -EBADMSG,
            Self::Bus(zbus::Error::MethodError(name, ..)) => name.as_str() == EBADMSG_NAME,
            _ => false,
        }
    }

    fn failure(&self) -> Failure {
        if self.is_damage() {
            Failure::Damaged
        } else {
            Failure::NotWritten
        }
    }
}

/// The update applied last, until the player knows what became of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    version: String,
    /// The directory it is read from.
    source: PathBuf,
    /// The boot in which it was applied.
    boot: String,
    /// Whether it was written whole.
    ready: bool,
}

/// Where updates are read from and remembered.
#[derive(Debug)]
pub struct Files {
    /// The directory where sysupdate looks for updates, a link to the drive.
    pub source: PathBuf,
    pub record: PathBuf,
}

/// What this boot is.
pub struct Boot {
    pub id: String,
    /// The version that runs.
    pub version: String,
}

/// Starts the thread that looks for updates and applies them: a drive that
/// answers slowly holds back nothing else.
pub fn start(
    files: Files,
    commands: async_channel::Receiver<Command>,
    report: impl Fn(Report) + Send + 'static,
) -> io::Result<()> {
    let boot = Boot {
        id: fs::read_to_string(BOOT_ID)?.trim().to_owned(),
        version: About::read().version.unwrap_or_default(),
    };
    thread::Builder::new()
        .name("updates".into())
        .spawn(move || {
            // Writing takes as long as the drive does.
            let connect = async || bus::system_waiting(None).await;
            block_on(Updates::new(files, boot, report).serve(connect, commands));
        })?;
    Ok(())
}

/// Looks for updates and applies them, one thing at a time, as sysupdate does.
pub struct Updates<R> {
    files: Files,
    boot: Boot,
    report: R,
}

impl<R: Fn(Report)> Updates<R> {
    pub fn new(files: Files, boot: Boot, report: R) -> Self {
        Self {
            files,
            boot,
            report,
        }
    }

    /// Tells what became of the update applied last, then serves `commands`
    /// until their channel closes. Each has a connection from `connect`. The
    /// end of a trial is told once the shell has started: a version that fails before
    /// leaves the record to the one that takes its place.
    pub async fn serve(
        &self,
        connect: impl AsyncFn() -> zbus::Result<Connection>,
        commands: async_channel::Receiver<Command>,
    ) {
        let mut tried = None;
        if let Some(record) = self.recorded() {
            if record.boot == self.boot.id {
                self.resume(&connect, record).await;
            } else {
                tried = Some(record);
            }
        }
        while let Ok(command) = commands.recv().await {
            match command {
                Command::Look { drive, mounts } => {
                    (self.report)(self.found(&connect, drive, mounts).await);
                }
                Command::Apply(update) => match self.apply(&connect, &update).await {
                    Ok(version) => self.ready(version),
                    Err(error) => self.stopped(&error),
                },
                Command::Started => {
                    if let Some(record) = tried.take() {
                        self.tell_trial(record);
                    }
                }
            }
        }
    }

    /// What `drive`, seen at `mounts`, holds for this console.
    async fn found(
        &self,
        connect: &impl AsyncFn() -> zbus::Result<Connection>,
        drive: DriveId,
        mounts: Vec<PathBuf>,
    ) -> Report {
        let seen = {
            let look = pin!(self.look(connect, mounts));
            match future::select(look, Timer::after(LOOK_TIMEOUT)).await {
                Either::Left((seen, _)) => seen,
                Either::Right(_) => Err(Error::NoAnswer),
            }
        };
        match seen {
            Ok(Some((version, source))) => {
                info!(version, "an update is on the USB drive");
                Report::Found(Update {
                    drive,
                    version,
                    source,
                })
            }
            Ok(None) => {
                info!("no newer version is on the USB drive");
                Report::NotFound(drive)
            }
            Err(error) => {
                warn!(%error, "cannot look for an update");
                if error.is_damage() {
                    Report::Untrusted(drive)
                } else {
                    Report::NotFound(drive)
                }
            }
        }
    }

    /// The version newer than the one that runs in the first of `mounts` that
    /// holds updates, and that one.
    async fn look(
        &self,
        connect: &impl AsyncFn() -> zbus::Result<Connection>,
        mounts: Vec<PathBuf>,
    ) -> Result<Option<(String, PathBuf)>, Error> {
        let source = unblock(move || mounts.into_iter().find(|mount| is_source(mount)));
        let Some(source) = source.await else {
            return Ok(None);
        };
        let bus = connect().await?;
        self.prepare(&bus, &source).await?;
        let version = host(&bus).await?.check_new().await?;
        Ok((!version.is_empty()).then_some((version, source)))
    }

    /// Writes the update, then has it start at the next boot.
    async fn apply(
        &self,
        connect: &impl AsyncFn() -> zbus::Result<Connection>,
        update: &Update,
    ) -> Result<String, Error> {
        let bus = connect().await?;
        let _awake = stay_awake(&bus).await;
        self.prepare(&bus, &update.source).await?;
        let mut record = Record {
            version: update.version.clone(),
            source: update.source.clone(),
            boot: self.boot.id.clone(),
            ready: false,
        };
        self.remember(&record)?;
        // Named, a version would need an administrator: this is the newest one.
        let host = host(&bus).await?;
        let jobs = Jobs::follow(&bus).await?;
        info!(version = update.version, "applying the update");
        let (version, id, job) = host.acquire("", 0).await?;
        record.version.clone_from(&version);
        self.remember(&record)?;
        jobs.end(id, &job, |progress| self.applying(&record, progress))
            .await?;
        self.install(&bus, &host, &record).await?;
        Ok(version)
    }

    /// Has the version of `record`, which is written, start at the next boot.
    async fn install(
        &self,
        bus: &Connection,
        host: &TargetProxy<'_>,
        record: &Record,
    ) -> Result<(), Error> {
        let jobs = Jobs::follow(bus).await?;
        let (_, id, job) = host.install("", 0).await?;
        jobs.end(id, &job, |_| {}).await?;
        self.remember_ready(record);
        Ok(())
    }

    /// The version of `record` starts at the next boot, recorded or not.
    fn remember_ready(&self, record: &Record) {
        let ready = Record {
            ready: true,
            ..record.clone()
        };
        if let Err(error) = self.remember(&ready) {
            warn!(%error, "cannot keep the record of the update");
        }
    }

    fn ready(&self, version: String) {
        info!(version, "the update is ready");
        (self.report)(Report::Ready { version });
    }

    fn stopped(&self, error: &Error) {
        error!(%error, "the update stopped");
        self.forget();
        (self.report)(Report::Stopped(error.failure()));
    }

    fn applying(&self, record: &Record, progress: u8) {
        (self.report)(Report::Applying {
            version: record.version.clone(),
            source: record.source.clone(),
            progress,
        });
    }

    /// Points sysupdate to `source`, and frees the slot that is not running.
    async fn prepare(&self, bus: &Connection, source: &Path) -> Result<(), Error> {
        let link = &self.files.source;
        let new = link.with_extension("new");
        match fs::remove_file(&new) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        symlink(source, &new)?;
        fs::rename(&new, link)?;
        Ok(system_units::run(bus, PREPARE).await?)
    }

    /// Goes on with the update of `record`, which an earlier shell applied in
    /// this boot, or was applying.
    async fn resume(&self, connect: &impl AsyncFn() -> zbus::Result<Connection>, record: Record) {
        if !record.ready
            && let Err(error) = self.finish(connect, &record).await
        {
            self.stopped(&error);
            return;
        }
        self.ready(record.version);
    }

    /// Follows the job that an earlier shell started, then does what it had
    /// left to do.
    async fn finish(
        &self,
        connect: &impl AsyncFn() -> zbus::Result<Connection>,
        record: &Record,
    ) -> Result<(), Error> {
        let bus = connect().await?;
        let _awake = stay_awake(&bus).await;
        self.applying(record, 0);
        loop {
            let jobs = Jobs::follow(&bus).await?;
            let running = jobs.manager.list_jobs().await?;
            let Some((id, _, _, job)) = running
                .into_iter()
                .find(|(_, kind, ..)| kind == "acquire" || kind == "install")
            else {
                break;
            };
            jobs.end(id, &job, |progress| {
                self.applying(record, progress);
            })
            .await?;
        }
        let host = host(&bus).await?;
        let text = host.describe(&record.version, OFFLINE).await?;
        match serde_json::from_str::<Description>(&text)?.state() {
            State::Installed => {
                self.remember_ready(record);
                Ok(())
            }
            State::Acquired => self.install(&bus, &host, record).await,
            State::Unfinished => Err(Error::Unfinished),
        }
    }

    /// Tells how the trial of the version of `record`, applied before this
    /// boot, ended.
    fn tell_trial(&self, record: Record) {
        self.forget();
        let Record { version, ready, .. } = record;
        if version == self.boot.version {
            info!(version, "the system is updated");
            (self.report)(Report::Updated { version });
        } else if ready {
            warn!(version, "the update did not start");
            (self.report)(Report::RolledBack { version });
        }
    }

    fn recorded(&self) -> Option<Record> {
        let file = &self.files.record;
        let text = match fs::read_to_string(file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(error) => {
                warn!(file = %file.display(), %error, "cannot read the record of the update");
                return None;
            }
        };
        toml::from_str(&text)
            .inspect_err(|error| {
                warn!(file = %file.display(), %error, "the record of the update is damaged");
            })
            .ok()
    }

    fn remember(&self, record: &Record) -> io::Result<()> {
        files::replace(&self.files.record, record)
    }

    fn forget(&self) {
        let file = &self.files.record;
        match fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                warn!(file = %file.display(), %error, "cannot clear the record of the update");
            }
            _ => {}
        }
    }
}

fn is_source(mount: &Path) -> bool {
    mount.join(MANIFEST).is_file()
        && fs::read_dir(mount).is_ok_and(|files| {
            files.flatten().any(|file| {
                file.file_name()
                    .as_encoded_bytes()
                    .starts_with(FILES.as_bytes())
            })
        })
}

/// Keeps the console awake, or else lets a sleep delay the update.
async fn stay_awake(bus: &Connection) -> Option<OwnedFd> {
    logind::inhibit_through(bus, Inhibit::Sleep)
        .await
        .inspect_err(|error| warn!(%error, "cannot keep the console awake"))
        .ok()
}

/// The target that updates the system.
async fn host(bus: &Connection) -> Result<TargetProxy<'static>, Error> {
    let targets = ManagerProxy::new(bus).await?.list_targets().await?;
    let (_, _, path) = targets
        .into_iter()
        .find(|(class, ..)| class == HOST)
        .ok_or(Error::NoTarget)?;
    Ok(TargetProxy::builder(bus).path(path).build().await?)
}

/// What sysupdate knows of a version on the console.
#[derive(Deserialize)]
#[serde(default)]
struct Description {
    installed: bool,
    partial: bool,
    pending: bool,
    incomplete: bool,
}

impl Default for Description {
    fn default() -> Self {
        Self {
            installed: false,
            partial: true,
            pending: true,
            incomplete: true,
        }
    }
}

/// How far a version on the console is.
enum State {
    /// Not written whole.
    Unfinished,
    /// Written, and not yet to start at the next boot.
    Acquired,
    Installed,
}

impl Description {
    fn state(&self) -> State {
        if !self.installed || self.partial || self.incomplete {
            State::Unfinished
        } else if self.pending {
            State::Acquired
        } else {
            State::Installed
        }
    }
}

/// The ends of sysupdate's jobs, and its own, from before one starts.
struct Jobs {
    bus: Connection,
    manager: ManagerProxy<'static>,
    removed: JobRemovedStream,
    owner: OwnerChangedStream<'static>,
}

impl Jobs {
    async fn follow(bus: &Connection) -> zbus::Result<Self> {
        let manager = ManagerProxy::new(bus).await?;
        let removed = manager.receive_job_removed().await?;
        let owner = manager.inner().receive_owner_changed().await?;
        Ok(Self {
            bus: bus.clone(),
            manager,
            removed,
            owner,
        })
    }

    /// Waits for the end of a job, and reports its progress.
    async fn end(self, id: u64, job: &OwnedObjectPath, report: impl Fn(u8)) -> Result<(), Error> {
        let proxy = JobProxy::builder(&self.bus).path(job).build().await?;
        let mut progress = proxy.receive_progress_changed().await;
        let reports = pin!(async {
            while let Some(change) = progress.next().await {
                // A job that has just ended answers no more.
                if let Ok(percent) = change.get().await {
                    report(u8::try_from(percent.min(100)).unwrap_or(100));
                }
            }
        });
        let ended = self.removed.filter_map(async |signal| {
            let ended = signal.args().ok()?;
            (ended.id == id).then_some(match ended.status {
                0 => Ok(()),
                status => Err(Error::Job(status)),
            })
        });
        let gone = self
            .owner
            .filter_map(async |owner| owner.is_none().then_some(Err(Error::Lost)));
        let mut end = pin!(stream::select(ended, gone));
        let ended = match future::select(end.next(), reports).await {
            Either::Left((ended, _)) => ended,
            Either::Right(((), ended)) => ended.await,
        };
        ended.unwrap_or(Err(Error::Lost))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use hearth_test_inputplumber::SystemBus;
    use hearth_test_sysupdate::{DAMAGED, FakeSysupdate, Writing, Written};
    use zbus::connection::Builder;

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// A console that runs version 1, its files in `dir`.
    struct Console {
        dir: tempfile::TempDir,
        sysupdate: hearth_test_sysupdate::Updates,
    }

    impl Console {
        fn new(sysupdate: hearth_test_sysupdate::Updates) -> io::Result<Self> {
            let dir = tempfile::tempdir()?;
            fs::create_dir(dir.path().join("drive"))?;
            for file in [MANIFEST, "hearth_2.efi"] {
                fs::write(dir.path().join("drive").join(file), "")?;
            }
            Ok(Self { dir, sysupdate })
        }

        fn record(&self) -> PathBuf {
            self.dir.path().join("update.toml")
        }

        fn remember(&self, version: &str, boot: &str, ready: bool) -> io::Result<()> {
            files::replace(
                &self.record(),
                &Record {
                    version: version.into(),
                    source: self.update().source,
                    boot: boot.into(),
                    ready,
                },
            )
        }

        fn update(&self) -> Update {
            Update {
                drive: DriveId(1),
                version: "2".into(),
                source: self.dir.path().join("drive"),
            }
        }

        /// Starts the shell and has it do `commands`; what it reports.
        fn run(&self, commands: &[Command]) -> Result<Vec<Report>, Box<dyn std::error::Error>> {
            let bus = SystemBus::start(self.dir.path())?;
            let reports = Arc::new(Mutex::new(Vec::new()));
            let reported = Arc::clone(&reports);
            let updates = Updates::new(
                Files {
                    source: self.dir.path().join("update"),
                    record: self.record(),
                },
                Boot {
                    id: "this".into(),
                    version: "1".into(),
                },
                move |report| {
                    if let Ok(mut reports) = reported.lock() {
                        reports.push(report);
                    }
                },
            );
            let (sender, receiver) = async_channel::unbounded();
            for command in commands {
                sender.try_send(command.clone())?;
            }
            drop(sender);
            let _sysupdate = FakeSysupdate::start(bus.address(), self.sysupdate.clone())?;
            let connect = async || Builder::address(bus.address()).build().await;
            block_on(updates.serve(connect, receiver));
            let reports = reports.lock().map_err(|error| error.to_string())?;
            Ok(reports.clone())
        }
    }

    fn look(console: &Console) -> Command {
        Command::Look {
            drive: DriveId(1),
            mounts: vec![console.dir.path().into(), console.update().source],
        }
    }

    #[test]
    fn a_drive_with_a_newer_version_offers_it() -> TestResult {
        let console = Console::new(hearth_test_sysupdate::Updates {
            newer: Some("2"),
            ..Default::default()
        })?;
        let reports = console.run(&[look(&console)])?;
        assert_eq!(reports, [Report::Found(console.update())]);
        let source = fs::read_link(console.dir.path().join("update"))?;
        assert_eq!(source, console.update().source);
        Ok(())
    }

    #[test]
    fn a_drive_without_a_newer_version_offers_nothing() -> TestResult {
        let console = Console::new(hearth_test_sysupdate::Updates::default())?;
        let nothing = [Report::NotFound(DriveId(1))];
        assert_eq!(console.run(&[look(&console)])?, nothing);
        let empty = Command::Look {
            drive: DriveId(1),
            mounts: vec![console.dir.path().into()],
        };
        assert_eq!(console.run(&[empty])?, nothing);
        Ok(())
    }

    #[test]
    fn updates_that_nothing_vouches_for_are_told() -> TestResult {
        let console = Console::new(hearth_test_sysupdate::Updates {
            untrusted: true,
            ..Default::default()
        })?;
        assert_eq!(
            console.run(&[look(&console)])?,
            [Report::Untrusted(DriveId(1))]
        );
        Ok(())
    }

    #[test]
    fn an_update_applied_is_remembered_until_it_runs() -> TestResult {
        let console = Console::new(hearth_test_sysupdate::Updates {
            newer: Some("2"),
            ..Default::default()
        })?;
        let ready = Report::Ready {
            version: "2".into(),
        };
        let reports = console.run(&[Command::Apply(console.update())])?;
        assert_eq!(reports.last(), Some(&ready));
        assert_eq!(console.run(&[])?, [ready], "after a restart of the shell");
        Ok(())
    }

    #[test]
    fn an_update_that_stops_leaves_no_record() -> TestResult {
        for (status, failure) in [(DAMAGED, Failure::Damaged), (1, Failure::NotWritten)] {
            let console = Console::new(hearth_test_sysupdate::Updates {
                newer: Some("2"),
                writing: Writing::Ends(status),
                ..Default::default()
            })?;
            let reports = console.run(&[Command::Apply(console.update())])?;
            assert_eq!(reports.last(), Some(&Report::Stopped(failure)));
            assert_eq!(console.run(&[])?, []);
        }
        Ok(())
    }

    #[test]
    fn a_service_that_leaves_ends_the_update() -> TestResult {
        let console = Console::new(hearth_test_sysupdate::Updates {
            newer: Some("2"),
            writing: Writing::Vanishes,
            ..Default::default()
        })?;
        let reports = console.run(&[Command::Apply(console.update())])?;
        assert_eq!(reports.last(), Some(&Report::Stopped(Failure::NotWritten)));
        Ok(())
    }

    #[test]
    fn the_next_boot_tells_what_became_of_the_update() -> TestResult {
        let console = Console::new(hearth_test_sysupdate::Updates::default())?;
        let version = |version: &str| version.to_owned();
        for (recorded, ready, expected) in [
            (
                "1",
                true,
                vec![Report::Updated {
                    version: version("1"),
                }],
            ),
            (
                "2",
                true,
                vec![Report::RolledBack {
                    version: version("2"),
                }],
            ),
            ("2", false, vec![]),
        ] {
            console.remember(recorded, "last", ready)?;
            assert_eq!(console.run(&[])?, [], "the shell has not started");
            let started = [Command::Started, Command::Started];
            assert_eq!(console.run(&started)?, expected);
            assert_eq!(console.run(&started)?, [], "told once");
        }
        Ok(())
    }

    #[test]
    fn a_shell_that_restarts_during_an_update_goes_on_with_it() -> TestResult {
        let ready = Report::Ready {
            version: "2".into(),
        };
        let stopped = Report::Stopped(Failure::NotWritten);
        for (running, written, expected) in [
            (None, Written::Installed, &ready),
            (None, Written::Acquired, &ready),
            (Some(0), Written::Acquired, &ready),
            (None, Written::Partly, &stopped),
            (Some(1), Written::Partly, &stopped),
        ] {
            let console = Console::new(hearth_test_sysupdate::Updates {
                newer: Some("2"),
                running,
                written,
                ..Default::default()
            })?;
            console.remember("2", "this", false)?;
            let reports = console.run(&[])?;
            let applying = Report::Applying {
                version: "2".into(),
                source: console.update().source,
                progress: 0,
            };
            assert_eq!(reports.first(), Some(&applying));
            assert_eq!(reports.last(), Some(expected), "{running:?}, {written:?}");
            let left = Some(expected).filter(|&report| *report == ready);
            assert_eq!(console.run(&[])?, Vec::from_iter(left.cloned()));
        }
        Ok(())
    }

    #[test]
    fn a_drive_with_the_signed_list_of_someone_else_is_left_alone() -> TestResult {
        let console = Console::new(hearth_test_sysupdate::Updates {
            untrusted: true,
            ..Default::default()
        })?;
        fs::remove_file(console.update().source.join("hearth_2.efi"))?;
        assert_eq!(
            console.run(&[look(&console)])?,
            [Report::NotFound(DriveId(1))]
        );
        Ok(())
    }
}
