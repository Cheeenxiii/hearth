//! A stand-in for logind on the private system bus: it announces a shutdown,
//! and tells when the shell lets it go on.

use std::io::{PipeReader, Read};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::OwnedFd;

const BUS_NAME: &str = "org.freedesktop.login1";
const PATH: &str = "/org/freedesktop/login1";

pub struct FakeLogind {
    bus: Connection,
    inhibitors: mpsc::Receiver<PipeReader>,
    restarts: mpsc::Receiver<()>,
}

impl FakeLogind {
    pub fn start(address: &str) -> Result<Self> {
        let (taken, inhibitors) = mpsc::channel();
        let (restart, restarts) = mpsc::channel();
        let bus = Builder::address(address)?
            .serve_at(PATH, Manager { taken, restart })?
            .name(BUS_NAME)?
            .build()
            .context("cannot stand in for logind")?;
        Ok(Self {
            bus,
            inhibitors,
            restarts,
        })
    }

    /// The next inhibitor a shell takes, or has taken.
    pub fn inhibitor(&self, timeout: Duration) -> Result<Inhibitor> {
        let mut pipe = self
            .inhibitors
            .recv_timeout(timeout)
            .context("the shell takes no inhibitor")?;
        let (released, inhibitor) = mpsc::channel();
        thread::spawn(move || {
            // Every copy of the other end closes with the inhibitor.
            let end = pipe.read(&mut [0]);
            // The capture may be over.
            let _ = released.send(end);
        });
        Ok(Inhibitor(inhibitor))
    }

    /// Waits until a restart is asked for.
    pub fn wait_restart(&self, timeout: Duration) -> Result<()> {
        self.restarts
            .recv_timeout(timeout)
            .context("nothing asks for a restart")
    }

    /// Announces a shutdown.
    pub fn shut_down(&self) -> Result<()> {
        self.bus
            .emit_signal(
                None::<&str>,
                PATH,
                "org.freedesktop.login1.Manager",
                "PrepareForShutdown",
                &(true,),
            )
            .context("cannot announce a shutdown")
    }
}

/// The delay a shell holds a shutdown back with.
pub struct Inhibitor(mpsc::Receiver<std::io::Result<usize>>);

impl Inhibitor {
    pub fn is_held(&self) -> bool {
        matches!(self.0.try_recv(), Err(mpsc::TryRecvError::Empty))
    }

    pub fn wait_release(&self, timeout: Duration) -> Result<()> {
        self.0
            .recv_timeout(timeout)
            .context("the shell holds the shutdown back")??;
        Ok(())
    }
}

/// The part of logind's manager that the shell and the recovery client use.
struct Manager {
    taken: Sender<PipeReader>,
    restart: Sender<()>,
}

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl Manager {
    fn inhibit(
        &self,
        _what: &str,
        _who: &str,
        _why: &str,
        _mode: &str,
    ) -> zbus::fdo::Result<OwnedFd> {
        let failed = |error: &dyn std::fmt::Display| zbus::fdo::Error::Failed(error.to_string());
        let (reader, writer) = std::io::pipe().map_err(|error| failed(&error))?;
        self.taken.send(reader).map_err(|error| failed(&error))?;
        Ok(std::os::fd::OwnedFd::from(writer).into())
    }

    fn reboot(&self, _interactive: bool) -> zbus::fdo::Result<()> {
        self.restart
            .send(())
            .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))
    }

    fn can_suspend(&self) -> &str {
        "no"
    }

    #[zbus(property)]
    fn lid_closed(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn preparing_for_sleep(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn preparing_for_shutdown(&self) -> bool {
        false
    }

    #[zbus(signal)]
    async fn prepare_for_shutdown(emitter: &SignalEmitter<'_>, start: bool) -> zbus::Result<()>;
}
