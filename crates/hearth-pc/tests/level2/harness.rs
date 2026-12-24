//! What the engine needs of a console, with a stand-in for Proton.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use hearth_test_unit::Unit;
use tempfile::TempDir;

/// What stays between two games: the content, the saves and the cache.
pub struct Console {
    dir: TempDir,
    units: u32,
}

impl Console {
    pub fn new() -> anyhow::Result<Console> {
        let console = Console {
            dir: tempfile::tempdir()?,
            units: 0,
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
    pub fn play(&mut self, player: &str, script: &str) -> anyhow::Result<Unit> {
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
    pub fn start(&mut self, player: &str) -> anyhow::Result<Unit> {
        self.start_in("content", "bin/game.exe", player, false)
    }

    /// Starts `program` of what an installer left.
    pub fn start_installed(&mut self, program: &str, player: &str) -> anyhow::Result<Unit> {
        self.start_in("staging/setup", program, player, true)
    }

    fn start_in(
        &mut self,
        files: &str,
        program: &str,
        player: &str,
        installed: bool,
    ) -> anyhow::Result<Unit> {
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
            .arg(self.path(files).join(program))
            .env("CACHE_DIRECTORY", self.path("cache"))
            .env("HEARTH_TEST_LOG", self.path("log"));
        Unit::start(engine, &self.path(format!("unit-{}", self.units)))
    }
}
