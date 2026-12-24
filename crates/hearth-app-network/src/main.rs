//! hearth-app-network: gives the network of one program its way out.
//!
//! A program of a recipe runs in a network of its own that leads nowhere
//! ([ADR 0059](../../../docs/adr/0059-the-network-of-a-program.md)). When its
//! recipe has `network`, the engine connects to the socket of this service.
//! `pasta` then joins the network of the engine to the console's, until the
//! connection ends.

use std::io::{self, Read as _, Write as _};
use std::os::fd::AsFd as _;
use std::os::unix::net::UnixStream;
use std::process::{Command, ExitCode, Stdio};

use anyhow::{Context as _, ensure};
use hearth_engine::unit::init_logging;
use rustix::net::sockopt::socket_peercred;
use rustix::process::Pid;

/// Where the program finds the console's resolver, as
/// `/usr/lib/hearth/program-resolv.conf` says: an address that no network uses.
const RESOLVER: &str = "169.254.1.1";

/// The console's resolver, systemd-resolved.
const CONSOLE_RESOLVER: &str = "127.0.0.53";

fn main() -> ExitCode {
    init_logging();
    match serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

fn serve() -> anyhow::Result<()> {
    // systemd gives the connection as standard input.
    let connection = io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .context("no connection")?;
    let engine = socket_peercred(&connection)
        .context("cannot tell which engine asks")?
        .pid;
    join(engine)?;
    let mut connection = UnixStream::from(connection);
    connection
        .write_all(b"1")
        .context("the engine left before its network was ready")?;
    // Only the end of the engine comes. That of this process ends pasta, which
    // is in its unit.
    let received = connection
        .read(&mut [0])
        .context("cannot wait for the engine")?;
    ensure!(received == 0, "the engine said something");
    Ok(())
}

/// Joins the network of `engine` to the console's. pasta goes to the background
/// once it is done.
fn join(engine: Pid) -> anyhow::Result<()> {
    let status = Command::new("pasta")
        .args(["--quiet", "--config-net", "--no-netns-quit"])
        // The program does not reach the loopback addresses of the console, and
        // what it listens on is offered to nobody.
        .args(["--no-map-gw", "--map-host-loopback", "none"])
        .args(["--map-guest-addr", "none"])
        .args(["--tcp-ports", "none", "--udp-ports", "none"])
        .args(["--tcp-ns", "none", "--udp-ns", "none"])
        .args(["--dns-forward", RESOLVER, "--dns-host", CONSOLE_RESOLVER])
        .arg(engine.to_string())
        .stdin(Stdio::null())
        .status()
        .context("cannot start pasta")?;
    ensure!(status.success(), "pasta failed: {status}");
    Ok(())
}
