//! What the engine needs of a console, with a stand-in for Proton.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use hearth_test_unit::Unit;
use tempfile::TempDir;

use crate::compositor::{Compositor, Shown};

/// A 4K television.
const TELEVISION: Shown = Shown {
    width: 3840,
    height: 2160,
};

pub type Game = Unit<Compositor>;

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

    /// Runs the installer `script`, made with the tool `kind`, unattended, and
    /// returns the engine's exit status. What it leaves is in `staging`.
    pub fn install(&mut self, kind: &str, script: &str) -> anyhow::Result<Option<i32>> {
        self.install_on(None, kind, script)
    }

    /// The same over the game in `setup`, which it updates.
    pub fn update(&mut self, display: Option<&str>, script: &str) -> anyhow::Result<Option<i32>> {
        self.run_installer(display, "inno", script, Some("setup"))
    }

    /// The same, on a `display` if there is one.
    pub fn install_on(
        &mut self,
        display: Option<&str>,
        kind: &str,
        script: &str,
    ) -> anyhow::Result<Option<i32>> {
        self.run_installer(display, kind, script, None)
    }

    fn run_installer(
        &mut self,
        display: Option<&str>,
        kind: &str,
        script: &str,
        game: Option<&str>,
    ) -> anyhow::Result<Option<i32>> {
        self.units += 1;
        let runtime = self.path(format!("unit-{}", self.units));
        for directory in [&runtime, &self.path("drive"), &self.path("staging")] {
            fs::create_dir_all(directory)?;
        }
        let installer = self.path("drive/setup quest.exe");
        fs::write(&installer, format!("MZ=\n{script}"))?;
        let mut engine = Command::new(env!("CARGO_BIN_EXE_hearth-pc"));
        match display {
            Some(display) => engine.env("WAYLAND_DISPLAY", display),
            None => engine.env_remove("WAYLAND_DISPLAY"),
        };
        engine.arg("install");
        if let Some(game) = game {
            engine.arg("--content-dir").arg(self.path(game));
        }
        let status = engine
            .args(["--kind", kind, "--proton"])
            .arg(self.path("proton"))
            .arg("--staging-dir")
            .arg(self.path("staging"))
            .arg(installer)
            .env("RUNTIME_DIRECTORY", &runtime)
            .env("CACHE_DIRECTORY", self.path("cache"))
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
        self.start_of("staging/setup", program, player)
    }

    /// Starts `program` of what an installer wrote in the directory `setup`.
    pub fn start_of(&mut self, setup: &str, program: &str, player: &str) -> anyhow::Result<Game> {
        self.start_in(setup, program, player, true)
    }

    fn start_in(
        &mut self,
        files: &str,
        program: &str,
        player: &str,
        installed: bool,
    ) -> anyhow::Result<Game> {
        self.units += 1;
        let saves = self.path("saves").join(player);
        fs::create_dir_all(&saves)?;
        let mut engine = Command::new(env!("CARGO_BIN_EXE_hearth-pc"));
        engine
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
            .env("CACHE_DIRECTORY", self.path("cache"))
            .env("HEARTH_TEST_LOG", self.path("log"));
        let directory = self.path(format!("unit-{}", self.units));
        Unit::start_with(engine, &directory, |socket| {
            Compositor::listen(socket, TELEVISION)
        })
    }
}
