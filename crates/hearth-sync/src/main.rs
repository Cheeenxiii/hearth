//! hearth-sync: joins this console to the other devices of the home
//! ([ADR 0070](../../../docs/adr/0070-one-home-of-paired-devices.md)).
//!
//! The service manager starts it when the shell connects to its socket, which it gives as
//! standard input. The program serves that connection and ends with it, so that nothing
//! listens on the network while the shell wants none of it. All that it has are the
//! connection and what the shell sends on it (`protocols/sync-link.md`).

use std::io;
use std::os::fd::AsFd as _;
use std::os::unix::net::UnixListener;
use std::process::ExitCode;

use anyhow::Context as _;
use tracing_subscriber::EnvFilter;

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        // The journal has the time.
        .without_time()
        .with_ansi(false)
        .with_writer(io::stderr)
        .init();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<()> {
    let socket = io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .context("no socket as standard input")?;
    let (link, _) = UnixListener::from(socket)
        .accept()
        .context("the shell cannot connect")?;
    hearth_sync::program::serve(link)?;
    Ok(())
}
