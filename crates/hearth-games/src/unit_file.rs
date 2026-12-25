//! The files that the shell keeps for a game unit in the user's runtime directory.

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

/// A file of a unit, removed when dropped.
#[derive(Debug)]
pub(crate) struct UnitFile(PathBuf);

impl UnitFile {
    /// Takes over the file at `path`, whether or not there is one.
    pub(crate) fn adopt(path: PathBuf) -> Self {
        Self(path)
    }

    /// Writes a new file that only the user can read.
    pub(crate) fn write(path: PathBuf, text: &str) -> io::Result<Self> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        let written = Self(path);
        file.write_all(text.as_bytes())?;
        Ok(written)
    }
}

impl Drop for UnitFile {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.0)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(path = %self.0.display(), "cannot remove a file of a game unit: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn a_file_is_the_users_alone_and_goes_with_its_owner() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a.achievements");
        let file = UnitFile::write(path.clone(), "format = 1\n")?;
        assert_eq!(fs::read_to_string(&path)?, "format = 1\n");
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
        assert!(UnitFile::write(path.clone(), "").is_err(), "never replaced");
        assert!(path.exists());
        drop(file);
        assert!(!path.exists());
        drop(UnitFile::adopt(path));
        Ok(())
    }
}
