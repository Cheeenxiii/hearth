//! Makes the controllers of other devices gamepads of the console
//! (`protocols/remote-pad.md`).
//!
//! The service manager gives it everything it has: the socket its clients come
//! to, and an open file of `/dev/uinput` for each gamepad there can be. It
//! opens nothing itself.

mod motors;
mod server;
mod uinput;

use anyhow::{Context, ensure};

use crate::server::{IDLE, Server};
use crate::uinput::Uinput;

/// The name of the descriptors that are files of `/dev/uinput`, as in the unit.
const UINPUT: &str = "uinput";

fn main() -> anyhow::Result<()> {
    let descriptors = sd_listen_fds::get().context("cannot take the descriptors of the unit")?;
    let mut listener = None;
    let mut gamepads = Vec::new();
    for (name, descriptor) in descriptors {
        let descriptor = descriptor.into_std();
        if name.as_deref() == Some(UINPUT) {
            gamepads.push(Uinput::new(descriptor).context("cannot use a file of /dev/uinput")?);
        } else {
            ensure!(listener.is_none(), "the unit has more than one socket");
            listener = Some(descriptor);
        }
    }
    let listener = listener.context("the unit has no socket")?;
    ensure!(!gamepads.is_empty(), "the unit has no file of /dev/uinput");
    Server::new(listener, gamepads).run(IDLE)
}
