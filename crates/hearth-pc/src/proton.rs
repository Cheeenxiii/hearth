//! Proton's launch script and Wine's server, as child processes.

use std::fs;
use std::os::linux::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::Context as _;
use rustix::process::getuid;

use crate::crash;

/// Proton as it is installed.
#[derive(Debug)]
pub struct Proton {
    directory: PathBuf,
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
        }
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
        let mut command = Command::new(self.directory.join("proton"));
        command
            .arg("waitforexitandrun")
            .env("STEAM_COMPAT_DATA_PATH", data)
            // Asked for by the script; there is no Steam.
            .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", "")
            // The fixes for a game without a known store and number.
            .env("UMU_ID", "umu-default")
            .env("PROTON_ENABLE_WAYLAND", "1")
            .env("WINEDEBUG", crash::WINE_DEBUG);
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

/// Whether Wine's server listens for the environment `data`. It goes on for a
/// few seconds after the last program.
pub fn server_listens(data: &Path) -> anyhow::Result<bool> {
    let prefix = prefix(data);
    let metadata =
        fs::metadata(&prefix).with_context(|| format!("cannot read {}", prefix.display()))?;
    let socket = format!(
        "/tmp/.wine-{}/server-{:x}-{:x}/socket",
        getuid().as_raw(),
        metadata.st_dev(),
        metadata.st_ino()
    );
    Ok(Path::new(&socket).exists())
}
