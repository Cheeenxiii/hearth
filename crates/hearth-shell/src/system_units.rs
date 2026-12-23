//! The units of the system that the player's session may start
//! (`docs/adr/0028-updates-and-installation-by-systemd.md`).

use futures_util::StreamExt;
use zbus::{Connection, OwnedObjectPath, proxy};

/// Requests a factory reset for the next start, then restarts the console.
pub const FACTORY_RESET: &str = "systemd-factory-reset-request.service";

#[proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1"
)]
trait Manager {
    fn subscribe(&self) -> zbus::Result<()>;

    fn start_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;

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
}

/// Starts `unit`, a oneshot, and waits until it has run. An error means that
/// it did not: a bus that goes away meanwhile, as it does when the console
/// restarts, is none.
pub async fn run(bus: &Connection, unit: &str) -> Result<(), Error> {
    let manager = ManagerProxy::new(bus).await?;
    manager.subscribe().await?;
    let mut jobs = manager.receive_job_removed().await?;
    let job = manager.start_unit(unit, "replace").await?;
    while let Some(ended) = jobs.next().await {
        let ended = ended.args()?;
        if ended.job == job {
            return match ended.result.as_str() {
                "done" => Ok(()),
                _ => Err(Error::Failed(ended.result)),
            };
        }
    }
    Ok(())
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
