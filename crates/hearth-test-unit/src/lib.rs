//! Test support: a game unit without systemd, for the engines of programs. The
//! engine runs with stand-ins for the compositor and the service manager.

use std::fs;
use std::os::unix::net::{UnixDatagram, UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, bail, ensure};
use zbus::connection::Builder;
use zbus::proxy;
use zbus::proxy::CacheProperties;

const TIMEOUT: Duration = Duration::from_secs(20);

#[proxy(
    interface = "org.hearth.Game1",
    default_service = "org.hearth.Game1",
    default_path = "/org/hearth/Game1"
)]
pub trait Game1 {
    fn pause(&self) -> zbus::Result<()>;
    fn resume(&self) -> zbus::Result<()>;
    #[zbus(property)]
    fn state(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn save_error(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn set_button_labels(&self, value: &str) -> zbus::Result<()>;
    #[zbus(property)]
    fn set_confirm_button(&self, value: &str) -> zbus::Result<()>;
}

/// A running engine, killed when the value is dropped.
pub struct Unit {
    engine: Child,
    runtime: PathBuf,
    compositor: Option<UnixListener>,
    connections: Vec<UnixStream>,
    notifications: UnixDatagram,
}

impl Unit {
    /// Starts `engine` with the variables of a unit, whose runtime directory
    /// and the sockets beside it are in `directory`, which is created.
    pub fn start(mut engine: Command, directory: &Path) -> anyhow::Result<Unit> {
        let runtime = directory.join("unit");
        fs::create_dir_all(&runtime)?;
        let wayland = directory.join("wayland");
        let notify = directory.join("notify");
        let compositor = UnixListener::bind(&wayland)?;
        let notifications = UnixDatagram::bind(&notify)?;
        notifications.set_read_timeout(Some(Duration::from_millis(20)))?;
        let engine = engine
            .env("RUNTIME_DIRECTORY", &runtime)
            .env("WAYLAND_DISPLAY", wayland)
            .env("NOTIFY_SOCKET", notify)
            .env_remove("JOURNAL_STREAM")
            .spawn()?;
        Ok(Unit {
            engine,
            runtime,
            compositor: Some(compositor),
            connections: Vec::new(),
            notifications,
        })
    }

    /// Waits for `READY=1`.
    pub fn ready(&mut self) -> anyhow::Result<()> {
        let started = Instant::now();
        let mut message = [0; 256];
        while started.elapsed() < TIMEOUT {
            if let Ok(length) = self.notifications.recv(&mut message)
                && message[..length].starts_with(b"READY=1")
            {
                return Ok(());
            }
            if let Some(status) = self.engine.try_wait()? {
                bail!("the engine ended before it was ready: {status}");
            }
        }
        bail!("the engine is not ready")
    }

    pub fn control(&self) -> anyhow::Result<Game1Proxy<'static>> {
        let stream = UnixStream::connect(self.runtime.join("game.sock"))?;
        zbus::block_on(async {
            let connection = Builder::unix_stream(stream).p2p().build().await?;
            Game1Proxy::builder(&connection)
                .cache_properties(CacheProperties::No)
                .build()
                .await
        })
        .context("cannot connect to the engine")
    }

    pub fn signal(&self, signal: &str) -> anyhow::Result<()> {
        kill(signal, &self.engine.id().to_string())
    }

    /// The engine that the started program runs as the first process of a PID
    /// namespace, its only child.
    pub fn first(&self) -> anyhow::Result<String> {
        let id = self.engine.id();
        let children = fs::read_to_string(format!("/proc/{id}/task/{id}/children"))?;
        Ok(children.trim().to_owned())
    }

    pub fn signal_first(&self, signal: &str) -> anyhow::Result<()> {
        kill(signal, &self.first()?)
    }

    /// Ends the compositor, with the connections it accepted.
    pub fn lose_compositor(&mut self) -> anyhow::Result<()> {
        let compositor = self.compositor.take().context("no compositor")?;
        self.connections.push(compositor.accept()?.0);
        self.connections.clear();
        Ok(())
    }

    pub fn wait(&mut self) -> anyhow::Result<ExitStatus> {
        let started = Instant::now();
        while started.elapsed() < TIMEOUT {
            if let Some(status) = self.engine.try_wait()? {
                return Ok(status);
            }
            thread::sleep(Duration::from_millis(10));
        }
        bail!("the engine still runs")
    }

    /// The engine's exit status, once the game has ended.
    pub fn status(&mut self) -> anyhow::Result<i32> {
        self.wait()?.code().context("the engine was killed")
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        let _ = self.engine.kill();
        let _ = self.engine.wait();
    }
}

/// Sends `signal`, by its name, to a process.
pub fn kill(signal: &str, process: &str) -> anyhow::Result<()> {
    let status = Command::new("kill")
        .args(["-s", signal, process])
        .status()?;
    ensure!(status.success(), "cannot signal process {process}");
    Ok(())
}

/// Waits until `path` exists.
pub fn wait_for(path: &Path) -> anyhow::Result<()> {
    let started = Instant::now();
    while !path.exists() {
        ensure!(
            started.elapsed() < TIMEOUT,
            "{} does not appear",
            path.display()
        );
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}
