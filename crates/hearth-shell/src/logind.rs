//! Sleep, restart and power off through logind (`docs/design/lifecycle.md`,
//! "Sleep and wake" and "Power off and restart"), the lid
//! (`docs/design/multi-screen.md`, "Lid") and the backlight.
//!
//! The shell holds a delay inhibitor for sleep and shutdown while the console
//! is awake. `PrepareForSleep(true)` gives it the time to pause a game, and
//! `PrepareForShutdown(true)` to close it; it then releases the inhibitor and
//! the system goes on. It takes a new one on `PrepareForSleep(false)`, or if
//! the shutdown is cancelled.

use futures_util::{StreamExt, future, stream};
use tracing::{error, info, warn};
use zbus::fdo::PropertiesProxy;
use zbus::proxy::CacheProperties;
use zbus::{Connection, OwnedFd};

use crate::state::{DisplayEvent, Input, PowerRequest};

const DESTINATION: &str = "org.freedesktop.login1";
const PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
/// The session of the caller, or the one its user has on the seat.
const SESSION_PATH: &str = "/org/freedesktop/login1/session/auto";
const SESSION: &str = "org.freedesktop.login1.Session";
/// logind's error for a sleep or power off asked while another is under
/// way.
const OPERATION_IN_PROGRESS: &str = "org.freedesktop.login1.OperationInProgress";

/// Takes a delay inhibitor for sleep and shutdown; either waits for it, up
/// to logind's `InhibitDelayMaxSec`, until the descriptor is closed.
pub async fn inhibit() -> zbus::Result<OwnedFd> {
    let bus = Connection::system().await?;
    let reply = bus
        .call_method(
            Some(DESTINATION),
            PATH,
            Some(MANAGER),
            "Inhibit",
            &(
                "sleep:shutdown",
                "Hearth",
                "Save the game before the console stops",
                "delay",
            ),
        )
        .await?;
    reply.body().deserialize()
}

/// logind's answer to a [`PowerRequest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// It is about to happen: logind announces it.
    Accepted,
    /// The console cannot sleep, `CanSuspend` says.
    Unavailable,
    /// A sleep or a power off is already under way, such as logind's own
    /// on a long press of the power key.
    UnderWay,
}

/// Whether `CanSuspend` answers `yes` (`docs/design/lifecycle.md`,
/// "Availability").
async fn can_sleep(bus: &Connection) -> zbus::Result<bool> {
    let reply = bus
        .call_method(Some(DESTINATION), PATH, Some(MANAGER), "CanSuspend", &())
        .await?;
    let answer: String = reply.body().deserialize()?;
    info!(answer, "CanSuspend");
    Ok(answer == "yes")
}

/// Asks logind for `request`, as the user of the active session.
pub async fn request(request: PowerRequest) -> zbus::Result<Answer> {
    let bus = Connection::system().await?;
    let method = match request {
        PowerRequest::Sleep if !can_sleep(&bus).await? => return Ok(Answer::Unavailable),
        PowerRequest::Sleep => "Suspend",
        PowerRequest::Restart => "Reboot",
        PowerRequest::PowerOff => "PowerOff",
    };
    match bus
        .call_method(Some(DESTINATION), PATH, Some(MANAGER), method, &(false,))
        .await
    {
        Ok(_) => Ok(Answer::Accepted),
        Err(zbus::Error::MethodError(name, _, _)) if name.as_str() == OPERATION_IN_PROGRESS => {
            Ok(Answer::UnderWay)
        }
        Err(error) => Err(error),
    }
}

/// Sets the raw brightness of the backlight `name`, as the user of the
/// session on the seat.
pub async fn set_backlight(name: &str, raw: u32) -> zbus::Result<()> {
    let bus = Connection::system().await?;
    bus.call_method(
        Some(DESTINATION),
        SESSION_PATH,
        Some(SESSION),
        "SetBrightness",
        &("backlight", name, raw),
    )
    .await?;
    Ok(())
}

/// Reports whether the console can sleep, now and after each wake, and
/// logind's `PrepareForSleep` and `PrepareForShutdown`, until the bus
/// connection ends.
pub async fn watch_power(report: impl Fn(Input)) {
    if let Err(error) = watch(&report).await {
        error!(%error, "cannot follow sleep and shutdown: games are not saved before them");
    }
}

async fn watch(report: &impl Fn(Input)) -> zbus::Result<()> {
    let bus = Connection::system().await?;
    let manager = zbus::Proxy::new(&bus, DESTINATION, PATH, MANAGER).await?;
    let sleep = manager.receive_signal("PrepareForSleep").await?;
    let shutdown = manager.receive_signal("PrepareForShutdown").await?;
    let mut signals = stream::select(
        sleep.map(|signal| (Phase::Sleep, signal)),
        shutdown.map(|signal| (Phase::Shutdown, signal)),
    );
    report_sleep_available(&bus, report).await;
    while let Some((phase, signal)) = signals.next().await {
        let start: bool = signal.body().deserialize()?;
        info!(?phase, start, "logind prepares");
        report(match (phase, start) {
            (Phase::Sleep, true) => Input::GoingToSleep,
            (Phase::Sleep, false) => Input::Woke,
            (Phase::Shutdown, true) => Input::ShuttingDown,
            (Phase::Shutdown, false) => Input::ShutdownCancelled,
        });
        if (phase, start) == (Phase::Sleep, false) {
            report_sleep_available(&bus, report).await;
        }
    }
    Ok(())
}

/// What logind announces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Sleep,
    Shutdown,
}

async fn report_sleep_available(bus: &Connection, report: &impl Fn(Input)) {
    match can_sleep(bus).await {
        Ok(available) => report(Input::SleepAvailable(available)),
        Err(error) => error!(%error, "cannot tell whether the console can sleep"),
    }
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
