//! Sleep through logind (`docs/design/lifecycle.md`, "Sleep and wake"), and
//! the lid (`docs/design/multi-screen.md`, "Lid").
//!
//! The shell holds a delay inhibitor for sleep while the console is awake.
//! `PrepareForSleep(true)` gives it the time to pause a game; it then
//! releases the inhibitor and the system suspends. It takes a new one on
//! `PrepareForSleep(false)`.

use futures_util::{StreamExt, future, stream};
use tracing::{error, info, warn};
use zbus::fdo::PropertiesProxy;
use zbus::proxy::CacheProperties;
use zbus::{Connection, OwnedFd};

use crate::state::{DisplayEvent, Input};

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

/// Reports logind's `LidClosed`, now and at each change, until the bus
/// connection ends. The lid counts as open when logind cannot tell at the
/// start; after that, the last answer stays.
pub async fn watch_lid(report: impl Fn(Input)) {
    let lid = |closed| report(Input::Display(DisplayEvent::LidClosed(closed)));
    if let Err(error) = follow_lid(&lid).await {
        error!(%error, "cannot follow the lid: it counts as open");
        lid(false);
    }
}

async fn follow_lid(report: &impl Fn(bool)) -> zbus::Result<()> {
    let bus = Connection::system().await?;
    let manager: zbus::Proxy<'_> = zbus::proxy::Builder::new(&bus)
        .destination(DESTINATION)
        .path(PATH)
        .interface(MANAGER)
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    let properties = PropertiesProxy::new(&bus, DESTINATION, PATH).await?;
    let changed = properties.receive_properties_changed().await?;
    // logind tells of no change when it starts again.
    let started = manager.receive_owner_changed().await?;
    let mut events = stream::select(
        changed.map(|_| ()),
        started.filter_map(|owner| future::ready(owner.map(|_| ()))),
    );
    report(manager.get_property("LidClosed").await?);
    while events.next().await.is_some() {
        match manager.get_property("LidClosed").await {
            Ok(closed) => report(closed),
            Err(error) => warn!(%error, "cannot read the lid: it counts as before"),
        }
    }
    Ok(())
}
