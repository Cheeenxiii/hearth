//! What an engine does as the main process of a game unit
//! (`protocols/engine-manifest.md`).

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context as _;
use sd_notify::NotifyState;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::prelude::*;

/// Time to put what the game wrote on the storage once the game has ended. The
/// storage may first have to take everything else that is pending on it, such
/// as a game being imported.
const SAVE_TIMEOUT: Duration = Duration::from_mins(1);

/// Name of the control socket in the unit's runtime directory.
const CONTROL_SOCKET: &str = "game.sock";

/// The unit's runtime directory: systemd sets `RUNTIME_DIRECTORY` from the
/// unit's `RuntimeDirectory=`, the first entry when there are several.
pub fn runtime_directory() -> anyhow::Result<PathBuf> {
    let directories =
        std::env::var_os("RUNTIME_DIRECTORY").context("RUNTIME_DIRECTORY is not set")?;
    let first = directories
        .to_str()
        .and_then(|d| d.split(':').next())
        .filter(|d| !d.is_empty())
        .context("RUNTIME_DIRECTORY is not a directory list")?;
    Ok(PathBuf::from(first))
}

/// The engine's cache, if the unit has one: systemd sets `CACHE_DIRECTORY`
/// from the unit's `CacheDirectory=`, the first entry when there are several.
pub fn cache_directory() -> Option<PathBuf> {
    let directories = std::env::var_os("CACHE_DIRECTORY")?;
    let first = directories
        .to_str()?
        .split(':')
        .next()
        .filter(|d| !d.is_empty())?;
    Some(PathBuf::from(first))
}

/// Where the engine serves `org.hearth.Game1`.
pub fn control_socket_path() -> anyhow::Result<PathBuf> {
    Ok(runtime_directory()?.join(CONTROL_SOCKET))
}

/// Tells the service manager that the game runs and its control socket listens.
pub fn notify_ready() {
    notify(NotifyState::Ready);
}

/// Asks the service manager to kill the engine once `patience` passes without a
/// [`notify_alive`].
pub fn notify_watchdog(patience: Duration) {
    let microseconds = u32::try_from(patience.as_micros()).unwrap_or(u32::MAX);
    notify(NotifyState::WatchdogUsec(microseconds));
}

/// Gives the service manager the sign of life that [`notify_watchdog`] asks for.
pub fn notify_alive() {
    notify(NotifyState::Watchdog);
}

/// Asks the service manager to wait `more` for [`notify_ready`], or for the end
/// after [`notify_stopping`], from now on.
pub fn extend_timeout(more: Duration) {
    let microseconds = u32::try_from(more.as_micros()).unwrap_or(u32::MAX);
    notify(NotifyState::ExtendTimeoutUsec(microseconds));
}

/// Tells the service manager how far an installation is, in thousandths.
pub fn notify_progress(thousandths: u32) {
    notify(NotifyState::Status(&thousandths.to_string()));
}

/// Tells the service manager that the engine is ending and may still write a save.
pub fn notify_stopping() {
    notify(NotifyState::Stopping);
    extend_timeout(SAVE_TIMEOUT);
}

fn notify(state: NotifyState<'_>) {
    if let Err(error) = sd_notify::notify(&[state]) {
        tracing::warn!(%error, "cannot notify the service manager");
    }
}

/// Logs to the journal when started by systemd with its output on the
/// journal (`JOURNAL_STREAM` is set), else to stderr.
pub fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let journal = std::env::var_os("JOURNAL_STREAM")
        .is_some()
        .then(|| tracing_journald::layer().ok())
        .flatten();
    let registry = tracing_subscriber::registry().with(filter);
    match journal {
        Some(journal) => registry.with(journal).init(),
        None => registry
            .with(
                tracing_subscriber::fmt::layer()
                    .with_writer(std::io::stderr)
                    .with_ansi(false),
            )
            .init(),
    }
}
