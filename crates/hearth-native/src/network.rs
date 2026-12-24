//! The network of a program whose recipe has one: `hearth-app-network` joins
//! the unit's own to the console's.

use std::io::Read as _;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context as _;

/// Time the network has to be ready. After it, the program starts without one.
const PATIENCE: Duration = Duration::from_secs(5);

/// Where the engine asks, and the program must not.
pub fn socket() -> anyhow::Result<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?;
    Ok(PathBuf::from(runtime).join("hearth-app-network"))
}

/// Joins the network, for as long as the connection is open. To be called before the engine
/// enters a user namespace of its own, since the network belongs to the unit's.
pub fn join() -> anyhow::Result<UnixStream> {
    let mut service =
        UnixStream::connect(socket()?).context("cannot connect to hearth-app-network")?;
    service
        .set_read_timeout(Some(PATIENCE))
        .context("cannot limit the wait for the network")?;
    service
        .read_exact(&mut [0])
        .context("hearth-app-network did not join the network")?;
    Ok(service)
}
