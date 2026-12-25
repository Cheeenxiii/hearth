//! The units of the system that the player's session may start, and those it
//! may stop (`docs/adr/0028-updates-and-installation-by-systemd.md`,
//! `docs/adr/0036-networkmanager-for-an-optional-network.md`).

use futures_util::StreamExt;
use zbus::{Connection, OwnedObjectPath, proxy};

/// Requests a factory reset for the next start, then restarts the console.
pub const FACTORY_RESET: &str = "systemd-factory-reset-request.service";
/// Sets the clock from the network's time, for as long as it runs.
pub const NETWORK_TIME: &str = "systemd-timesyncd.service";

/// A unit as systemd lists it: its name, its description, whether it is loaded,
/// its state, its state in the terms of its kind, the unit it follows, its
/// path, then its job.
pub type Listed = (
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

#[proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1"
)]
trait Manager {
    fn subscribe(&self) -> zbus::Result<()>;

    fn start_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;

    fn restart_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;

    fn stop_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;

    fn list_units_by_patterns(
        &self,
        states: &[&str],
        patterns: &[&str],
    ) -> zbus::Result<Vec<Listed>>;

    #[zbus(signal)]
    fn job_removed(
        &self,
        id: u32,
        job: OwnedObjectPath,
        unit: String,
        result: String,
    ) -> zbus::Result<()>;
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Bus(#[from] zbus::Error),
    #[error("the unit ended as {0}")]
    Failed(String),
    /// The unit may still run.
    #[error("the bus went away before the unit ended")]
    Lost,
}

/// Starts `unit` and waits until it is up or, for a oneshot, until it has run.
/// One that is starting already is waited for too.
pub async fn run(bus: &Connection, unit: &str) -> Result<(), Error> {
    finish(bus, async |systemd| {
        systemd.start_unit(unit, "replace").await
    })
    .await
}

/// Starts `unit` anew, whether it runs or not, and waits until it is up.
pub async fn restart(bus: &Connection, unit: &str) -> Result<(), Error> {
    finish(bus, async |systemd| {
        systemd.restart_unit(unit, "replace").await
    })
    .await
}

/// Stops `unit` and waits until it has stopped.
pub async fn stop(bus: &Connection, unit: &str) -> Result<(), Error> {
    finish(bus, async |systemd| {
        systemd.stop_unit(unit, "replace").await
    })
    .await
}

/// Waits for the end of the job that `ask` asks for.
async fn finish(
    bus: &Connection,
    ask: impl AsyncFnOnce(&ManagerProxy<'_>) -> zbus::Result<OwnedObjectPath>,
) -> Result<(), Error> {
    let manager = ManagerProxy::new(bus).await?;
    manager.subscribe().await?;
    let mut jobs = manager.receive_job_removed().await?;
    let job = ask(&manager).await?;
    while let Some(ended) = jobs.next().await {
        let ended = ended.args()?;
        if ended.job == job {
            return match ended.result.as_str() {
                "done" => Ok(()),
                _ => Err(Error::Failed(ended.result)),
            };
        }
    }
    Err(Error::Lost)
}

/// The units whose name matches `pattern` that run or have run, each with its
/// state.
pub async fn started(bus: &Connection, pattern: &str) -> zbus::Result<Vec<(String, String)>> {
    let manager = ManagerProxy::new(bus).await?;
    let units = manager
        .list_units_by_patterns(&["activating", "active"], &[pattern])
        .await?;
    Ok(units
        .into_iter()
        .map(|(name, _, _, state, ..)| (name, state))
        .collect())
}

#[cfg(test)]
mod tests {
    use async_io::block_on;
    use hearth_test_inputplumber::SystemBus;
    use zbus::connection::Builder;
    use zbus::object_server::SignalEmitter;

    use super::*;

    const MANAGER_PATH: &str = "/org/freedesktop/systemd1";
    const JOB: &str = "/org/freedesktop/systemd1/job/7";
    const OTHER_JOB: &str = "/org/freedesktop/systemd1/job/6";

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// systemd's manager: another job ends before the one it starts, which ends
    /// as told.
    struct FakeManager(&'static str);

    #[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
    impl FakeManager {
        fn subscribe(&self) {}

        async fn start_unit(
            &self,
            name: String,
            _mode: &str,
            #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
        ) -> zbus::fdo::Result<OwnedObjectPath> {
            let (other, job) = (path(OTHER_JOB)?, path(JOB)?);
            Self::job_removed(&emitter, 6, other, "other.service".into(), "failed".into()).await?;
            Self::job_removed(&emitter, 7, job.clone(), name, self.0.into()).await?;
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

    fn path(path: &'static str) -> zbus::fdo::Result<OwnedObjectPath> {
        OwnedObjectPath::try_from(path)
            .map_err(|error| zbus::fdo::Error::InvalidArgs(error.to_string()))
    }

    /// Runs the unit, whose job ends as `result`.
    fn run_to(result: &'static str) -> Result<Result<(), Error>, Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        block_on(async {
            let _systemd = Builder::address(bus.address())
                .name("org.freedesktop.systemd1")
                .serve_at(MANAGER_PATH, FakeManager(result))
                .build()
                .await?;
            let console = Builder::address(bus.address()).build().await?;
            Ok(run(&console, FACTORY_RESET).await)
        })
    }

    #[test]
    fn the_result_of_the_job_tells_whether_the_unit_has_run() -> TestResult {
        assert!(run_to("done")?.is_ok());
        for result in ["failed", "timeout", "dependency"] {
            assert!(matches!(run_to(result)?, Err(Error::Failed(ended)) if ended == result));
        }
        Ok(())
    }
}
