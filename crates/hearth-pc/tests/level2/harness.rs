//! A game unit without systemd: the engine, with stand-ins for Proton, the
//! compositor and the service manager.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixDatagram, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, bail, ensure};
use tempfile::TempDir;
use zbus::connection::Builder;
use zbus::proxy;
use zbus::proxy::CacheProperties;

use crate::compositor::{Compositor, Shown};

/// A 4K television.
const TELEVISION: Shown = Shown {
    width: 3840,
    height: 2160,
};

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
}

/// What stays between two games: the content, the saves and the cache.
pub struct Console {
    dir: TempDir,
    units: u32,
    /// What the driver tells of the GPU.
    pub gpu_power: &'static str,
    pub vulkan: &'static str,
}

impl Console {
    pub fn new() -> anyhow::Result<Console> {
        let console = Console {
            dir: tempfile::tempdir()?,
            units: 0,
            gpu_power: "unknown",
            vulkan: "unknown",
        };
        for directory in ["proton/files/bin", "content/bin", "cache", "saves"] {
            fs::create_dir_all(console.path(directory))?;
        }
        console.set_proton_version("1 proton-one")?;
        for (name, script) in [
            ("proton/proton", include_str!("proton.sh")),
            ("proton/files/bin/wineserver", include_str!("wineserver.sh")),
        ] {
            fs::write(console.path(name), script)?;
            fs::set_permissions(console.path(name), Permissions::from_mode(0o755))?;
        }
        Ok(console)
    }

    pub fn path(&self, name: impl AsRef<Path>) -> PathBuf {
        self.dir.path().join(name)
    }

    pub fn set_proton_version(&self, version: &str) -> anyhow::Result<()> {
        Ok(fs::write(self.path("proton/version"), version)?)
    }

    /// Makes Proton fail before it starts a program.
    pub fn break_proton(&self) -> anyhow::Result<()> {
        Ok(fs::write(self.path("log.broken"), "")?)
    }

    /// Makes the preparation of an environment last until this is undone.
    pub fn hold_preparation(&self, hold: bool) -> anyhow::Result<()> {
        let path = self.path("log.slow");
        if hold {
            fs::write(path, "")?;
        } else {
            fs::remove_file(path)?;
        }
        Ok(())
    }

    /// What the stand-ins noted, one word or two a line.
    pub fn log(&self) -> String {
        fs::read_to_string(self.path("log")).unwrap_or_default()
    }

    /// Starts the program `script`, in the game's `bin/`, for `player`.
    pub fn play(&mut self, player: &str, script: &str) -> anyhow::Result<Game> {
        fs::write(self.path("content/bin/game.exe"), format!("MZ=\n{script}"))?;
        self.start(player)
    }

    /// Runs the installer `script`, made with the tool `kind`, and returns the
    /// engine's exit status. What it leaves is in `staging`.
    pub fn install(&mut self, kind: &str, script: &str) -> anyhow::Result<Option<i32>> {
        self.units += 1;
        let runtime = self.path(format!("unit-{}", self.units));
        for directory in [&runtime, &self.path("drive"), &self.path("staging")] {
            fs::create_dir_all(directory)?;
        }
        let installer = self.path("drive/setup quest.exe");
        fs::write(&installer, format!("MZ=\n{script}"))?;
        let status = Command::new(env!("CARGO_BIN_EXE_hearth-pc"))
            .args(["install", "--kind", kind, "--proton"])
            .arg(self.path("proton"))
            .arg("--staging-dir")
            .arg(self.path("staging"))
            .arg(installer)
            .env("RUNTIME_DIRECTORY", &runtime)
            .env("CACHE_DIRECTORY", self.path("cache"))
            .env("WAYLAND_DISPLAY", "a compositor out of reach")
            .env("HEARTH_TEST_LOG", self.path("log"))
            .env_remove("JOURNAL_STREAM")
            .status()?;
        Ok(status.code())
    }

    /// Starts what is in the game's `bin/game.exe`.
    pub fn start(&mut self, player: &str) -> anyhow::Result<Game> {
        self.start_in("content", "bin/game.exe", player, false)
    }

    /// Starts `program` of what an installer left.
    pub fn start_installed(&mut self, program: &str, player: &str) -> anyhow::Result<Game> {
        self.start_in("staging/setup", program, player, true)
    }

    fn start_in(
        &mut self,
        files: &str,
        program: &str,
        player: &str,
        installed: bool,
    ) -> anyhow::Result<Game> {
        self.units += 1;
        let runtime = self.path(format!("unit-{}", self.units));
        fs::create_dir(&runtime)?;
        let saves = self.path("saves").join(player);
        fs::create_dir_all(&saves)?;
        let compositor = Compositor::listen(&runtime.join("wayland"), TELEVISION)?;
        let notifications = UnixDatagram::bind(runtime.join("notify"))?;
        notifications.set_read_timeout(Some(Duration::from_millis(20)))?;
        let engine = Command::new(env!("CARGO_BIN_EXE_hearth-pc"))
            .arg("run")
            .arg("--proton")
            .arg(self.path("proton"))
            .arg("--save-dir")
            .arg(saves)
            .arg("--content-dir")
            .arg(self.path(files))
            .args(["--installed", &installed.to_string()])
            .args(["--gpu", "A GPU"])
            .args(["--gpu-power", self.gpu_power, "--pixel-power", "225"])
            .args(["--vulkan", self.vulkan])
            .arg(self.path(files).join(program))
            .env("RUNTIME_DIRECTORY", &runtime)
            .env("CACHE_DIRECTORY", self.path("cache"))
            .env("WAYLAND_DISPLAY", runtime.join("wayland"))
            .env("NOTIFY_SOCKET", runtime.join("notify"))
            .env("HEARTH_TEST_LOG", self.path("log"))
            .env_remove("JOURNAL_STREAM")
            .spawn()?;
        Ok(Game {
            engine,
            runtime,
            compositor: Some(compositor),
            notifications,
        })
    }
}

/// A running engine.
pub struct Game {
    engine: Child,
    runtime: PathBuf,
    compositor: Option<Compositor>,
    notifications: UnixDatagram,
}

impl Game {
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

    /// Ends the compositor, with the connections it accepted.
    pub fn lose_compositor(&mut self) -> anyhow::Result<()> {
        self.compositor.take().context("no compositor")?;
        Ok(())
    }

    /// The height of the display that the game was offered.
    pub fn offered(&self) -> anyhow::Result<u32> {
        Ok(self.compositor.as_ref().context("no compositor")?.offered())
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

impl Drop for Game {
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
