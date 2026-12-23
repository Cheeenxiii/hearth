//! The files the shell keeps its own state in.

use std::fs::File;
use std::io::{self, Write as _};
use std::path::Path;

use serde::Serialize;
use tempfile::NamedTempFile;

/// Writes `content` as TOML in place of `file`, in one step, so that a power
/// cut leaves what was there before or after.
pub(crate) fn replace(file: &Path, content: &impl Serialize) -> io::Result<()> {
    let text = toml::to_string(content).map_err(io::Error::other)?;
    let dir = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let mut new = NamedTempFile::new_in(dir)?;
    new.write_all(text.as_bytes())?;
    new.as_file().sync_all()?;
    new.persist(file)?;
    File::open(dir)?.sync_all()
}
