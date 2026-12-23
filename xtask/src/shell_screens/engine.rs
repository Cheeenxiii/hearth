//! The engine of the played game: `hearth-emu` with the test core of its
//! level 2 scenarios, started by the manifest the image installs for the
//! Game Boy Advance, its paths aside.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, ensure};

use crate::run_command;

const MANIFEST: &str = "cores/mgba/engine.toml";
/// Its name in the directory of manifests.
const INSTALLED_MANIFEST: &str = "mgba.toml";
const TEST_CORE: &str = "crates/hearth-emu/tests/level2/test_core.c";
/// The programs the manifest names.
const HOST_PATH: &str = "/usr/bin/hearth-emu";
const CORE_PATH: &str = "/usr/lib/libretro/mgba_libretro.so";

pub struct Engine {
    manifests: PathBuf,
}

impl Engine {
    /// Installs the engine in `dir`, which game units reach, from the
    /// programs built in `bin`.
    pub fn install(root: &Path, bin: &Path, dir: &Path) -> Result<Self> {
        let host = dir.join("hearth-emu");
        fs::copy(bin.join("hearth-emu"), &host).context("cannot install hearth-emu")?;
        let core = dir.join("test_core.so");
        run_command(
            Command::new("cc")
                .args(["-std=c11", "-D_DEFAULT_SOURCE", "-O2", "-shared", "-fPIC"])
                .arg("-o")
                .arg(&core)
                .arg(root.join(TEST_CORE))
                .arg("-lm"),
        )?;

        let mut manifest = fs::read_to_string(root.join(MANIFEST))
            .with_context(|| format!("cannot read {MANIFEST}"))?;
        for (installed, built) in [(HOST_PATH, &host), (CORE_PATH, &core)] {
            let built = built.to_str().context("the games directory is not UTF-8")?;
            ensure!(
                manifest.contains(installed),
                "{MANIFEST} does not name {installed}"
            );
            manifest = manifest.replace(installed, built);
        }
        let manifests = dir.join("engines");
        fs::create_dir(&manifests)?;
        fs::write(manifests.join(INSTALLED_MANIFEST), manifest)?;
        Ok(Self { manifests })
    }

    /// The directory of the engine manifests, for the shell.
    pub fn manifests(&self) -> &Path {
        &self.manifests
    }

    /// A copy of the manifests in the new directory `dir`, which a shell
    /// waits for until they are released.
    pub fn hold_manifests(&self, dir: &Path) -> Result<HeldManifests> {
        fs::create_dir(dir)?;
        let manifest = fs::read(self.manifests.join(INSTALLED_MANIFEST))?;
        let pipe = dir.join(INSTALLED_MANIFEST);
        run_command(Command::new("mkfifo").arg(&pipe))?;
        Ok(HeldManifests {
            dir: dir.to_owned(),
            pipe,
            manifest,
        })
    }
}

/// Manifests behind a named pipe: reading them takes until their release.
pub struct HeldManifests {
    dir: PathBuf,
    pipe: PathBuf,
    manifest: Vec<u8>,
}

impl HeldManifests {
    /// The directory, for the shell.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Lets the shell that reads the manifests have them.
    pub fn release(self, timeout: Duration) -> Result<()> {
        let (written, done) = mpsc::channel();
        // The pipe opens once the shell reads it, never if the shell is gone.
        thread::spawn(move || {
            let result = fs::write(&self.pipe, &self.manifest);
            // The capture may be over.
            let _ = written.send(result);
        });
        done.recv_timeout(timeout)
            .context("the shell does not read the manifests")?
            .context("cannot release the manifests")
    }
}
