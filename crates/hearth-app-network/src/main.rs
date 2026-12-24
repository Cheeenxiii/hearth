//! hearth-app-network: gives the network of one program its way out.
//!
//! A program of a recipe runs in a network of its own that leads nowhere
//! ([ADR 0059](../../../docs/adr/0059-the-network-of-a-program.md)). When its
//! recipe has `network`, the engine connects to the socket of this service.
//! `pasta` then joins the network of the engine to the console's, until the
//! connection ends.

use std::io::{self, BufRead as _, BufReader, Write as _};
use std::os::fd::AsFd as _;
use std::os::unix::net::UnixStream;
use std::process::{Child, ChildStdout, Command, ExitCode, Stdio};

use anyhow::{Context as _, ensure};
use hearth_engine::unit::init_logging;
use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::retry_on_intr;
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
    let mut pasta = join(engine)?;
    let mut connection = UnixStream::from(connection);
    connection
        .write_all(b"1")
        .context("the engine left before its network was ready")?;
    let ended = watch(&connection, &pasta)?;
    pasta.child.kill().context("cannot stop pasta")?;
    let status = pasta.child.wait().context("cannot wait for pasta")?;
    ensure!(
        ended == Ended::Engine,
        "pasta ended before the program, which has no network any more: {status}"
    );
    Ok(())
}

/// The process that carries the network.
struct Pasta {
    child: Child,
    /// Open for as long as pasta runs.
    output: ChildStdout,
}

/// Joins the network of `engine` to the console's.
fn join(engine: Pid) -> anyhow::Result<Pasta> {
    let mut child = Command::new("pasta")
        .args(["--foreground", "--quiet", "--config-net", "--no-netns-quit"])
        // It writes its process number once the network is ready.
        .args(["--pid", "/proc/self/fd/1"])
        // The program does not reach the loopback addresses of the console, and
        // what it listens on is offered to nobody.
        .args(["--no-map-gw", "--map-host-loopback", "none"])
        .args(["--map-guest-addr", "none"])
        .args(["--tcp-ports", "none", "--udp-ports", "none"])
        .args(["--tcp-ns", "none", "--udp-ns", "none"])
        .args(["--dns-forward", RESOLVER, "--dns-host", CONSOLE_RESOLVER])
        .arg(engine.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .context("cannot start pasta")?;
    let output = child.stdout.take().context("pasta has no output")?;
    let mut output = BufReader::new(output);
    let mut number = String::new();
    output
        .read_line(&mut number)
        .context("cannot wait for pasta")?;
    ensure!(!number.is_empty(), "pasta failed: {}", child.wait()?);
    Ok(Pasta {
        child,
        output: output.into_inner(),
    })
}

#[derive(Debug, PartialEq, Eq)]
enum Ended {
    Engine,
    Pasta,
}

/// Waits for the end of the engine, which is that of its connection, or of pasta.
/// Neither says anything more.
fn watch(connection: &UnixStream, pasta: &Pasta) -> anyhow::Result<Ended> {
    let mut ends = [
        PollFd::new(connection, PollFlags::IN),
        PollFd::new(&pasta.output, PollFlags::IN),
    ];
    retry_on_intr(|| poll(&mut ends, None)).context("cannot wait for the engine")?;
    Ok(if ends[0].revents().is_empty() {
        Ended::Pasta
    } else {
        Ended::Engine
    })
}
