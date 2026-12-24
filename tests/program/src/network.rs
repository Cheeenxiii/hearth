//! What a program with a network reaches, and what it does not.

use std::env;
use std::io::Read as _;
use std::net::{Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, ensure};

/// A server of the harness on the network of the console, which says [`GREETING`].
const SERVER: (Ipv4Addr, u16) = (Ipv4Addr::new(10, 0, 2, 100), 80);
const GREETING: &str = "reached\n";

/// The resolver of the console, which listens for the console alone.
const CONSOLE_RESOLVER: (Ipv4Addr, u16) = (Ipv4Addr::new(127, 0, 0, 53), 53);

/// A name for the address of [`CONSOLE_RESOLVER`] that only that resolver knows.
const RESOLVER_NAME: &str = "_localdnsstub";

const PATIENCE: Duration = Duration::from_secs(5);

pub fn check() -> Result<()> {
    let mut greeting = String::new();
    connect(SERVER)
        .context("the network leads nowhere")?
        .read_to_string(&mut greeting)
        .context("the server of the network says nothing")?;
    ensure!(greeting == GREETING, "the server said {greeting:?}");

    ensure!(
        connect(CONSOLE_RESOLVER).is_err(),
        "a loopback address of the console is in reach"
    );

    let mut addresses = (RESOLVER_NAME, 0)
        .to_socket_addrs()
        .context("the resolver does not answer")?;
    ensure!(
        addresses.any(|address| address.ip() == CONSOLE_RESOLVER.0),
        "the resolver does not know itself"
    );

    let runtime = env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?;
    ensure!(
        UnixStream::connect(Path::new(&runtime).join("hearth-app-network")).is_err(),
        "the service that joins networks is in reach"
    );
    Ok(())
}

fn connect(server: (Ipv4Addr, u16)) -> std::io::Result<TcpStream> {
    let stream = TcpStream::connect_timeout(&SocketAddr::from(server), PATIENCE)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    Ok(stream)
}
