//! What the engine needs of a console: an installed program, whose recipe
//! starts a shell script, and the directories of its players.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use hearth_test_unit::Unit;
use tempfile::TempDir;

/// Gives the engine what systemd does and it cannot do without: a `/run` of
/// its own, and to be the first process of its unit. `mount` needs the
/// privileges of the namespace, which the engine then gives up with its own.
const SANDBOX: [&str; 10] = [
    "--user",
    "--map-current-user",
    "--keep-caps",
    "--mount",
    "--pid",
    "--fork",
    "--kill-child",
    "sh",
    "-c",
    r#"mount -t tmpfs tmpfs /run && exec "$0" "$@""#,
];

/// What stays between two starts: the program, the saves and the cache.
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
        for directory in ["cache", "saves", "game/content/home"] {
            fs::create_dir_all(console.path(directory))?;
        }
        console.write("game/recipe.toml", include_str!("recipe.toml"))?;
        Ok(console)
    }

    pub fn path(&self, name: impl AsRef<Path>) -> PathBuf {
        self.dir.path().join(name)
    }

    pub fn write(&self, name: &str, content: &str) -> anyhow::Result<()> {
        let path = self.path(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        Ok(fs::write(path, content)?)
    }

    /// Starts the program `script` for `player`.
    pub fn play(&mut self, player: &str, script: &str) -> anyhow::Result<Unit> {
        let program = "game/content/program/bin/quest";
        self.write(program, &format!("#!/bin/sh\n{script}\n"))?;
        fs::set_permissions(self.path(program), Permissions::from_mode(0o755))?;
        self.start(player)
    }

    /// Starts what is installed for `player`.
    pub fn start(&mut self, player: &str) -> anyhow::Result<Unit> {
        self.units += 1;
        let saves = self.path("saves").join(player);
        fs::create_dir_all(&saves)?;
        let mut engine = Command::new("unshare");
        engine
            .args(SANDBOX)
            .arg(env!("CARGO_BIN_EXE_hearth-native"))
            .arg("run")
            .arg("--save-dir")
            .arg(saves)
            .arg("--content-dir")
            .arg(self.path("game"))
            .args(["--language", "fr", "--interface-size", "large"])
            .args(["--reduced-motion", "false", "--button-labels", "xbox"])
            .args(["--confirm-button", "bottom", "--picture", "sharp"])
            .args(["--surround", "black", "--fill-screen", "false"])
            .args(["--vibration", "true", "--player", "-Zoé $HOME"])
            .arg(self.path("game/recipe.toml"))
            .env("CACHE_DIRECTORY", self.path("cache"))
            .env("HEARTH_GAME", "quest")
            .env("HEARTH_PROFILE", player);
        Unit::start(engine, &self.path(format!("unit-{}", self.units)))
    }
}
