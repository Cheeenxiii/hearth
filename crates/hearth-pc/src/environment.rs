//! The Windows environment Proton prepares, shared by every game: the system
//! layer. It lives in the engine's cache, one directory for each version of
//! Proton, and is prepared again whenever it is missing.

use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::Context as _;

use crate::child::{spawn, wait_within};
use crate::crash;
use crate::layers::sync_file_system;
use crate::proton::{Proton, Server};

/// Time Proton may take to prepare the environment, beyond the
/// `TimeoutStartSec=` of a game's unit. It takes seconds; a slow storage has
/// room.
pub const PREPARATION_TIMEOUT: Duration = Duration::from_secs(300);

/// Changes when the engine prepares environments differently.
const REVISION: u32 = 1;

/// The system layer of one version of Proton.
#[derive(Debug)]
pub struct Environment {
    path: PathBuf,
}

impl Environment {
    /// The environment of `proton` in the engine's cache, prepared or not.
    pub fn of(proton: &Proton, cache: &Path) -> anyhow::Result<Environment> {
        let name = format!("{}-{REVISION}", proton.version()?);
        Ok(Environment {
            path: cache.join("environments").join(name),
        })
    }

    /// Prepares the environment, unless it is there, and waits until it is.
    pub fn ensure(&self, proton: &Proton, scratch: &Path) -> anyhow::Result<()> {
        if self.is_prepared() {
            return Ok(());
        }
        let preparation = Preparation::new(scratch, &std::env::current_exe()?)?;
        for mut step in [preparation.prepare(proton), preparation.settle(proton)] {
            let status = wait_within(spawn(&mut step)?, PREPARATION_TIMEOUT)?;
            anyhow::ensure!(
                status.success(),
                "Proton could not prepare the environment: {status}"
            );
        }
        self.install(preparation)
    }

    pub fn is_prepared(&self) -> bool {
        self.path.is_dir()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Puts a prepared environment in its place, whole or not at all, and
    /// deletes those of other versions.
    pub fn install(&self, preparation: Preparation) -> anyhow::Result<()> {
        let environments = self.path.parent().context("no directory of environments")?;
        fs::create_dir_all(environments)
            .with_context(|| format!("cannot create {}", environments.display()))?;
        for entry in fs::read_dir(environments)? {
            let entry = entry?;
            // Out of its place in one step: deleted there, it could be left
            // half gone and be used again after a rollback.
            if entry.path() != self.path {
                fs::rename(entry.path(), preparation.scratch.join(entry.file_name()))
                    .with_context(|| format!("cannot remove {}", entry.path().display()))?;
            }
        }
        fs::remove_file(&preparation.registration)?;
        sync_file_system(&fs::File::open(&preparation.data)?)?;
        match fs::rename(&preparation.data, &self.path) {
            // Another game prepared it meanwhile.
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::DirectoryNotEmpty | ErrorKind::AlreadyExists
                ) =>
            {
                Ok(())
            }
            outcome => outcome.context("cannot install the environment"),
        }
    }
}

/// An environment being prepared, apart from the one it will become.
#[derive(Debug)]
pub struct Preparation {
    /// Where it is, deleted when the game ends.
    scratch: PathBuf,
    data: PathBuf,
    registration: PathBuf,
}

impl Preparation {
    /// Starts in the directory `scratch`, for the engine `program`.
    pub fn new(scratch: &Path, program: &Path) -> anyhow::Result<Preparation> {
        let data = scratch.join("environment");
        fs::create_dir(&data).with_context(|| format!("cannot create {}", data.display()))?;
        let registration = data.join("crash.reg");
        fs::write(&registration, crash::registration(program)?)
            .with_context(|| format!("cannot write {}", registration.display()))?;
        Ok(Preparation {
            scratch: scratch.to_owned(),
            data,
            registration,
        })
    }

    /// Has Proton make the environment, and registers the engine in it.
    pub fn prepare(&self, proton: &Proton) -> Command {
        let mut command = proton.run(&self.data);
        command
            .args(["reg", "import"].map(OsStr::new))
            .arg(&self.registration);
        command
    }

    /// Waits until the registry is written.
    pub fn settle(&self, proton: &Proton) -> Command {
        proton.server(&self.data, Server::Wait)
    }
}
