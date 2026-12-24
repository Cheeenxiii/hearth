//! Test support: a fake systemd-sysupdate, as the shell updates the system
//! with it, and the fake systemd that starts the unit before each use.
//!
//! It writes nothing: a job ends as a test asks, at once or when it says.

use async_io::block_on;
use zbus::connection::Builder;
use zbus::object_server::{InterfaceDerefMut, SignalEmitter};
use zbus::{Connection, ObjectPath, ObjectServer, OwnedObjectPath};

const SYSTEMD: &str = "/org/freedesktop/systemd1";
const UNIT_JOB: &str = "/org/freedesktop/systemd1/job/1";
const INSTALL_JOB: &str = "/org/freedesktop/systemd1/job/2";
const INSTALL_JOB_ID: u32 = 2;
/// What the name of the unit that installs the system starts with.
const INSTALL_UNIT: &str = "hearth-install@";
const SYSUPDATE: &str = "/org/freedesktop/sysupdate1";
const TARGET: &str = "/org/freedesktop/sysupdate1/target/host";
/// The target that updates the system from the network.
const ONLINE_TARGET: &str = "/org/freedesktop/sysupdate1/target/component_online";
const JOB: &str = "/org/freedesktop/sysupdate1/job/_7";
const JOB_ID: u64 = 7;
/// A job of someone else, which ends just before each.
const OTHER_JOB: &str = "/org/freedesktop/sysupdate1/job/_6";
/// `SD_SYSUPDATE_OFFLINE`: about the console only, without the source.
const OFFLINE: u64 = 1;
/// The status of a job that found damage: `-EBADMSG`.
pub const DAMAGED: i32 = -74;

/// What sysupdate has to say, and to do.
#[derive(Debug, Clone)]
pub struct Updates {
    /// The version that runs.
    pub current: String,
    /// The version newer than the one that runs; none on the drive.
    pub newer: Option<&'static str>,
    /// Whether the signature of the list of files does not match it.
    pub untrusted: bool,
    pub online: Network,
    /// The status with which a job already running at the start ends.
    pub running: Option<i32>,
    /// How far the version asked about is on the console.
    pub written: Written,
    pub writing: Writing,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            current: "1".into(),
            newer: None,
            untrusted: false,
            online: Network::default(),
            running: None,
            written: Written::default(),
            writing: Writing::default(),
        }
    }
}

/// What the network has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Network {
    /// Nothing answers.
    #[default]
    Unanswered,
    HoldsNothingNewer,
    /// This version, newer than the one that runs.
    Holds(&'static str),
}

/// How far a version on the console is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Written {
    #[default]
    Partly,
    /// Whole, and still to install.
    Acquired,
    Installed,
}

/// How the writing of an update goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Writing {
    /// It ends at once, with this status.
    Ends(i32),
    /// It stays at this percentage until [`FakeSysupdate::end`].
    Waits(u32),
    /// The service leaves the bus as soon as it starts.
    Vanishes,
}

impl Default for Writing {
    fn default() -> Self {
        Self::Ends(0)
    }
}

/// systemd and systemd-sysupdate on a system bus, until it is dropped.
pub struct FakeSysupdate {
    bus: Connection,
}

impl FakeSysupdate {
    /// Starts them on the bus at `address`. Every unit succeeds at once, but
    /// that of an installation, which runs until
    /// [`FakeSysupdate::end_installation`].
    pub fn start(address: &str, updates: Updates) -> zbus::Result<Self> {
        let bus = Builder::address(address)
            .serve_at(SYSTEMD, Systemd { installing: None })
            .serve_at(
                SYSUPDATE,
                Manager {
                    running: updates.running,
                },
            )
            .serve_at(
                TARGET,
                Target {
                    origin: Origin::Drive,
                    updates: updates.clone(),
                },
            )
            .serve_at(
                ONLINE_TARGET,
                Target {
                    origin: Origin::Network,
                    updates,
                },
            )
            .name("org.freedesktop.systemd1")
            .name("org.freedesktop.sysupdate1")
            .build();
        let bus = block_on(bus)?;
        Ok(Self { bus })
    }

    /// Ends the installation that runs, as `result`: `done` or `failed`.
    pub fn end_installation(&self, result: &str) -> zbus::Result<()> {
        block_on(async {
            let systemd = self.bus.object_server().interface(SYSTEMD).await?;
            let mut running: InterfaceDerefMut<'_, Systemd> = systemd.get_mut().await;
            running.installing = None;
            let systemd = SignalEmitter::new(&self.bus, SYSTEMD)?;
            let (job, unit) = (object(INSTALL_JOB), INSTALL_UNIT.into());
            Systemd::job_removed(&systemd, INSTALL_JOB_ID, job, unit, result.into()).await
        })
    }

    /// Ends the writing that waits, with `status`.
    pub fn end(&self, status: i32) -> zbus::Result<()> {
        block_on(async {
            self.bus.object_server().remove::<Job, _>(JOB).await?;
            job_ended(&self.bus, status).await
        })
    }
}

fn object(path: &'static str) -> OwnedObjectPath {
    ObjectPath::from_static_str_unchecked(path).into()
}

async fn job_ended(bus: &Connection, status: i32) -> zbus::Result<()> {
    let manager = SignalEmitter::new(bus, SYSUPDATE)?;
    Manager::job_removed(&manager, JOB_ID, object(JOB), status).await
}

/// A unit as `ListUnitsByPatterns` returns it.
type Listed = (
    String,
    String,
    String,
    String,
    String,
    String,
    OwnedObjectPath,
    u32,
    String,
    OwnedObjectPath,
);

struct Systemd {
    /// The unit of the installation that runs.
    installing: Option<String>,
}

#[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
impl Systemd {
    fn subscribe(&self) {}

    /// Every pattern is that of the installation's unit.
    fn list_units_by_patterns(&self, _states: Vec<String>, _patterns: Vec<String>) -> Vec<Listed> {
        let installing = self.installing.iter().map(|name| {
            (
                name.clone(),
                String::new(),
                "loaded".into(),
                "activating".into(),
                "start".into(),
                String::new(),
                object(SYSTEMD),
                INSTALL_JOB_ID,
                "start".into(),
                object(INSTALL_JOB),
            )
        });
        installing.collect()
    }

    async fn start_unit(
        &mut self,
        name: String,
        _mode: &str,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        if name.starts_with(INSTALL_UNIT) {
            self.installing = Some(name);
            return Ok(object(INSTALL_JOB));
        }
        Self::job_removed(&emitter, 1, object(UNIT_JOB), name, "done".into()).await?;
        Ok(object(UNIT_JOB))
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

struct Manager {
    /// The status of the job that runs until it is listed.
    running: Option<i32>,
}

#[zbus::interface(name = "org.freedesktop.sysupdate1.Manager")]
impl Manager {
    fn list_targets(&self) -> Vec<(String, String, OwnedObjectPath)> {
        vec![
            ("component".into(), "online".into(), object(ONLINE_TARGET)),
            ("host".into(), "host".into(), object(TARGET)),
        ]
    }

    async fn list_jobs(
        &mut self,
        #[zbus(connection)] bus: &Connection,
    ) -> zbus::fdo::Result<Vec<(u64, String, u32, OwnedObjectPath)>> {
        let Some(status) = self.running.take() else {
            return Ok(Vec::new());
        };
        job_ended(bus, status).await?;
        Ok(vec![(JOB_ID, "acquire".into(), 50, object(JOB))])
    }

    #[zbus(signal)]
    async fn job_removed(
        emitter: &SignalEmitter<'_>,
        id: u64,
        job: OwnedObjectPath,
        status: i32,
    ) -> zbus::Result<()>;
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "System.Error")]
enum Refusal {
    #[zbus(error)]
    Bus(zbus::Error),
    #[zbus(name = "EBADMSG")]
    BadMessage(String),
    #[zbus(name = "ENODATA")]
    NoVersion(String),
    #[zbus(name = "EINVAL")]
    Invalid(String),
    #[zbus(name = "EIO")]
    Failed(String),
}

#[derive(Clone, Copy)]
enum Origin {
    Drive,
    Network,
}

struct Target {
    origin: Origin,
    updates: Updates,
}

impl Target {
    /// The version newer than the one that runs, where it is read from.
    fn newer(&self) -> Result<Option<&'static str>, Refusal> {
        match (self.origin, self.updates.online) {
            (Origin::Drive, _) => Ok(self.updates.newer),
            (Origin::Network, Network::Holds(version)) => Ok(Some(version)),
            (Origin::Network, Network::HoldsNothingNewer) => Ok(None),
            (Origin::Network, Network::Unanswered) => {
                Err(Refusal::Failed("nothing answers".into()))
            }
        }
    }

    /// The version that a job is about. Named, it would need an
    /// administrator.
    fn newest(&self, named: &str) -> Result<String, Refusal> {
        if !named.is_empty() {
            return Err(Refusal::Invalid(format!("{named} is named")));
        }
        let version = self.newer()?.map(str::to_owned);
        version.ok_or_else(|| Refusal::NoVersion("no update".into()))
    }
}

#[zbus::interface(name = "org.freedesktop.sysupdate1.Target")]
impl Target {
    fn list(&self, _flags: u64) -> Result<Vec<String>, Refusal> {
        if self.updates.untrusted {
            return Err(Refusal::BadMessage("bad signature".into()));
        }
        let versions = self.newer()?.into_iter().chain([&*self.updates.current]);
        Ok(versions.map(str::to_owned).collect())
    }

    fn describe(&self, version: &str, flags: u64) -> Result<String, Refusal> {
        let available = flags != OFFLINE && self.newer()? == Some(version);
        let partial = self.updates.written == Written::Partly;
        let pending = self.updates.written == Written::Acquired;
        Ok(format!(
            r#"{{"version":"{version}","available":{available},"installed":true,"partial":{partial},"pending":{pending},"incomplete":false,"contents":[]}}"#
        ))
    }

    async fn acquire(
        &self,
        version: &str,
        _flags: u64,
        #[zbus(connection)] bus: &Connection,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> Result<(String, u64, OwnedObjectPath), Refusal> {
        let version = self.newest(version)?;
        match self.updates.writing {
            Writing::Ends(status) => {
                let manager = SignalEmitter::new(bus, SYSUPDATE)?;
                Manager::job_removed(&manager, JOB_ID - 1, object(OTHER_JOB), -5).await?;
                job_ended(bus, status).await?;
            }
            Writing::Waits(progress) => {
                server.at(JOB, Job { progress }).await?;
            }
            Writing::Vanishes => {
                bus.release_name("org.freedesktop.sysupdate1").await?;
            }
        }
        Ok((version, JOB_ID, object(JOB)))
    }

    async fn install(
        &self,
        version: &str,
        _flags: u64,
        #[zbus(connection)] bus: &Connection,
    ) -> Result<(String, u64, OwnedObjectPath), Refusal> {
        let version = self.newest(version)?;
        job_ended(bus, 0).await?;
        Ok((version, JOB_ID, object(JOB)))
    }
}

struct Job {
    progress: u32,
}

#[zbus::interface(name = "org.freedesktop.sysupdate1.Job")]
impl Job {
    #[zbus(property)]
    fn progress(&self) -> u32 {
        self.progress
    }
}
