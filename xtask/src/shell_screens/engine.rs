//! The engine of the played game: `hearth-emu` with the test core of its
//! level 2 scenarios, started by the manifest the image installs for the
//! Game Boy Advance, its paths aside.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};

use crate::run_command;

const MANIFEST: &str = "cores/mgba/engine.toml";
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
        fs::write(manifests.join("mgba.toml"), manifest)?;
        Ok(Self { manifests })
    }

    /// The directory of the engine manifests, for the shell.
    pub fn manifests(&self) -> &Path {
        &self.manifests
    }
}
