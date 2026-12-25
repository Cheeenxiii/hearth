//! Proton's launch script and Wine's server, as child processes.

use std::fs::{self, DirBuilder};
use std::io::ErrorKind;
use std::os::linux::fs::MetadataExt as _;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::Context as _;
use inotify::{Inotify, WatchMask};
use rustix::process::getuid;

use crate::crash;

/// Proton as it is installed.
#[derive(Debug)]
pub struct Proton {
    directory: PathBuf,
    /// No driver offers Vulkan.
    without_vulkan: bool,
}

/// What `wineserver` is asked about an environment.
#[derive(Clone, Copy, Debug)]
pub enum Server {
    /// Return once no Windows program is left.
    Wait,
    /// End every Windows program, and write the registry.
    Kill,
}

impl Proton {
    pub fn new(directory: &Path) -> Proton {
        Proton {
            directory: directory.to_owned(),
            without_vulkan: false,
        }
    }

    /// Has it draw Direct3D with OpenGL, since no driver offers Vulkan. Its script does
    /// not find that by itself.
    pub fn without_vulkan(mut self) -> Proton {
        self.without_vulkan = true;
        self
    }

    /// Its name and build, as one word: `1797544394-cachyos-11.0-20261204-native`.
    pub fn version(&self) -> anyhow::Result<String> {
        let path = self.directory.join("version");
        let version =
            fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
        let words: Vec<_> = version.split_whitespace().collect();
        let word = words.join("-");
        anyhow::ensure!(
            !word.is_empty() && !word.contains('/'),
            "{} names no version",
            path.display()
        );
        Ok(word)
    }

    /// Runs a program in the environment `data` once the programs already in it
    /// have ended. The script prepares the environment first if it is not.
    pub fn run(&self, data: &Path) -> Command {
        self.script("waitforexitandrun", data)
    }

    /// Runs a program in the environment `data`, which is prepared, without
    /// what the script does for games.
    pub fn run_prepared(&self, data: &Path) -> Command {
        self.script("runinprefix", data)
    }

    /// The same, for nobody to see. An installer that `run` starts without a
    /// display never ends.
    pub fn run_without_display(&self, data: &Path) -> Command {
        let mut command = self.run_prepared(data);
        command.env_remove("WAYLAND_DISPLAY");
        command
    }

    fn script(&self, verb: &str, data: &Path) -> Command {
        let mut command = Command::new(self.directory.join("proton"));
        command
            .arg(verb)
            .env("STEAM_COMPAT_DATA_PATH", data)
            // Asked for by the script; there is no Steam.
            .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", "")
            // The fixes for a game without a known store and number.
            .env("UMU_ID", "umu-default")
            .env("PROTON_ENABLE_WAYLAND", "1")
            // The sandbox has no udev to tell of a controller that connects during the
            // game; SDL then follows /dev/input (ADR 0032).
            .env("SDL_JOYSTICK_DISABLE_UDEV", "1")
            .env("WINEDEBUG", crash::WINE_DEBUG);
        if self.without_vulkan {
            command.env("PROTON_USE_WINED3D", "1");
        }
        command
    }

    pub fn server(&self, data: &Path, request: Server) -> Command {
        let mut command = Command::new(self.directory.join("files/bin/wineserver"));
        command.env("WINEPREFIX", prefix(data)).arg(match request {
            Server::Wait => "-w",
            Server::Kill => "-k",
        });
        command
    }
}

/// The Wine prefix of the environment `data`.
pub fn prefix(data: &Path) -> PathBuf {
    data.join("pfx")
}

/// Tells whether Wine ran in an environment. Proton's script ends with the
/// status of the program, which may be any, and with 1 for a failure of its
/// own: only a server that never came tells the second from the first.
#[derive(Debug)]
pub struct ServerWatch(Inotify);

impl ServerWatch {
    /// Watches from now on for the server of the environment `data`.
    pub fn new(data: &Path) -> anyhow::Result<ServerWatch> {
        let prefix = prefix(data);
        let metadata =
            fs::metadata(&prefix).with_context(|| format!("cannot read {}", prefix.display()))?;
        // Where the server listens, which it creates for its user alone.
        let directory = PathBuf::from(format!(
            "/tmp/.wine-{}/server-{:x}-{:x}",
            getuid().as_raw(),
            metadata.st_dev(),
            metadata.st_ino()
        ));
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&directory)
            .with_context(|| format!("cannot create {}", directory.display()))?;
        let inotify = Inotify::init()?;
        inotify
            .watches()
            .add(&directory, WatchMask::CREATE)
            .with_context(|| format!("cannot watch {}", directory.display()))?;
        Ok(ServerWatch(inotify))
    }

    /// Whether the server has listened, even if it is gone.
    pub fn saw_server(&mut self) -> anyhow::Result<bool> {
        let mut buffer = [0; 1024];
        loop {
            match self.0.read_events(&mut buffer) {
                Ok(mut events) => {
                    if events.any(|event| event.name.is_some_and(|name| name == "socket")) {
                        return Ok(true);
                    }
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(false),
                Err(error) => return Err(error).context("cannot read what Wine's server did"),
            }
        }
    }
}
