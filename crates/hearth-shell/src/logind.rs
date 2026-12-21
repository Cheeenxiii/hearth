//! Sleep through logind (`docs/design/lifecycle.md`, "Sleep and wake").
//!
//! The shell holds a delay inhibitor for sleep while the console is awake.
//! `PrepareForSleep(true)` gives it the time to pause a game; it then
//! releases the inhibitor and the system suspends. It takes a new one on
//! `PrepareForSleep(false)`.

use futures_util::StreamExt;
use tracing::{error, info};
use zbus::Connection;
use zbus::OwnedFd;

use crate::state::Input;

const DESTINATION: &str = "org.freedesktop.login1";
const PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
/// logind's error for a sleep or power off asked while another is under
/// way.
const OPERATION_IN_PROGRESS: &str = "org.freedesktop.login1.OperationInProgress";

/// Takes a delay inhibitor for sleep; sleep waits for it, up to logind's
/// `InhibitDelayMaxSec`, until the descriptor is closed.
pub async fn delay_sleep() -> zbus::Result<OwnedFd> {
    let bus = Connection::system().await?;
    let reply = bus
        .call_method(
            Some(DESTINATION),
            PATH,
            Some(MANAGER),
            "Inhibit",
            &(
                "sleep",
                "Hearth",
                "Pause the game before the console sleeps",
                "delay",
            ),
        )
        .await?;
    reply.body().deserialize()
}

/// logind's answer to a request for sleep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Suspend {
    /// The system is going to sleep.
    Started,
    /// `CanSuspend` did not answer `yes`; its answer.
    Unavailable(String),
    /// A sleep or a power off is already under way, such as logind's own
    /// on a long press of the power key.
    UnderWay,
}

/// Asks logind to suspend the system, as the user of the active session,
/// where `CanSuspend` answers `yes` (`docs/design/lifecycle.md`,
/// "Availability").
pub async fn suspend() -> zbus::Result<Suspend> {
    let bus = Connection::system().await?;
    let reply = bus
        .call_method(Some(DESTINATION), PATH, Some(MANAGER), "CanSuspend", &())
        .await?;
    let answer: String = reply.body().deserialize()?;
    if answer != "yes" {
        return Ok(Suspend::Unavailable(answer));
    }
    match bus
        .call_method(Some(DESTINATION), PATH, Some(MANAGER), "Suspend", &(false,))
        .await
    {
        Ok(_) => Ok(Suspend::Started),
        Err(zbus::Error::MethodError(name, _, _)) if name.as_str() == OPERATION_IN_PROGRESS => {
            Ok(Suspend::UnderWay)
        }
        Err(error) => Err(error),
    }
}

/// Reports logind's `PrepareForSleep` as `GoingToSleep` and `Woke` until
/// the bus connection ends.
pub async fn watch_sleep(report: impl Fn(Input)) {
    if let Err(error) = watch(&report).await {
        error!(%error, "cannot follow sleep: games are not paused before it");
    }
}

async fn watch(report: &impl Fn(Input)) -> zbus::Result<()> {
    let bus = Connection::system().await?;
    let manager = zbus::Proxy::new(&bus, DESTINATION, PATH, MANAGER).await?;
    let mut signals = manager.receive_signal("PrepareForSleep").await?;
    while let Some(signal) = signals.next().await {
        let start: bool = signal.body().deserialize()?;
        info!(start, "PrepareForSleep");
        report(if start {
            Input::GoingToSleep
        } else {
            Input::Woke
        });
    }
    Ok(())
}
