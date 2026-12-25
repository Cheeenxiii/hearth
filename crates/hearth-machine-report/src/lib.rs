//! What the drivers of the machine say it can run
//! ([ADR 0048](../../../docs/adr/0048-what-a-machine-can-run.md)): the report that the
//! program `hearth-machine` writes for the shell. It is a crate of its own, so that who reads
//! the report does not link the drivers.

mod opengl_es;

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use crate::opengl_es::OpenGlEs;

/// The report, in the runtime directory of the session.
const REPORT: &str = "hearth/machine.toml";

/// What the drivers and the kernel said. A field without a value is something they did not say.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Machine {
    /// The raw power of the GPU that games draw with, in billions of operations a second.
    pub gpu_power: Option<u32>,
    /// What this GPU and its driver call themselves.
    pub gpu: Option<String>,
    /// The latest version of OpenGL ES that the driver of this GPU offers.
    pub opengl_es: Option<OpenGlEs>,
    /// Whether a driver offers Vulkan 1.1 or later.
    pub vulkan: Option<bool>,
    /// The extensions of the processor, as the kernel names them.
    pub processor: Option<BTreeSet<String>>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("XDG_RUNTIME_DIR is not set")]
    NoSession,
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Read(#[from] toml::de::Error),
    #[error(transparent)]
    Write(#[from] toml::ser::Error),
}

impl Machine {
    /// Where the report of this session is, once it is written.
    pub fn report() -> Result<PathBuf, Error> {
        let runtime_dir = env::var_os("XDG_RUNTIME_DIR").ok_or(Error::NoSession)?;
        Ok(Path::new(&runtime_dir).join(REPORT))
    }

    /// Reads the report of this session.
    pub fn read() -> Result<Machine, Error> {
        Self::read_from(&Self::report()?)
    }

    /// Writes the report of this session, in one step for who reads it.
    pub fn write(&self) -> Result<(), Error> {
        self.write_to(&Self::report()?)
    }

    /// Removes the report of this session, if there is one: a machine that cannot be asked
    /// again must not keep the answers of a GPU that is gone.
    pub fn forget() -> Result<(), Error> {
        Self::forget_at(&Self::report()?)
    }

    fn read_from(path: &Path) -> Result<Machine, Error> {
        Ok(toml::from_str(&fs::read_to_string(path)?)?)
    }

    fn write_to(&self, path: &Path) -> Result<(), Error> {
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory)?;
        }
        let new = path.with_extension("new");
        fs::write(&new, toml::to_string(self)?)?;
        fs::rename(&new, path)?;
        Ok(())
    }

    fn forget_at(path: &Path) -> Result<(), Error> {
        match fs::remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_read_as_it_was_written() -> Result<(), Error> {
        let session = tempfile::tempdir()?;
        let path = session.path().join(REPORT);
        let known = Machine {
            gpu_power: Some(1638),
            gpu: Some("AMD Custom GPU 0405, OpenGL ES 3.2 Mesa 26.0".to_owned()),
            opengl_es: Some(OpenGlEs { major: 3, minor: 2 }),
            vulkan: Some(false),
            processor: Some(BTreeSet::from(["avx".to_owned(), "sse4_2".to_owned()])),
        };
        for machine in [known, Machine::default()] {
            machine.write_to(&path)?;
            assert_eq!(Machine::read_from(&path)?, machine);
        }
        Ok(())
    }

    #[test]
    fn a_forgotten_report_is_gone() -> Result<(), Error> {
        let session = tempfile::tempdir()?;
        let path = session.path().join(REPORT);
        Machine::forget_at(&path)?;
        Machine::default().write_to(&path)?;
        Machine::forget_at(&path)?;
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn a_missing_or_damaged_report_is_an_error() -> io::Result<()> {
        let session = tempfile::tempdir()?;
        let path = session.path().join("machine.toml");
        assert!(matches!(Machine::read_from(&path), Err(Error::Io(_))));
        fs::write(&path, "gpu_power = \"fast\"")?;
        assert!(matches!(Machine::read_from(&path), Err(Error::Read(_))));
        Ok(())
    }
}
