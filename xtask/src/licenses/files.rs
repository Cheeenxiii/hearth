//! Listing and installing files.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Every file under `directory`, relative to it and sorted. Links are not followed.
pub fn files_under(directory: &Path) -> Result<Vec<PathBuf>> {
    let context = || format!("failed to read {}", directory.display());
    let mut files = Vec::new();
    for entry in fs::read_dir(directory).with_context(context)? {
        let entry = entry.with_context(context)?;
        let name = PathBuf::from(entry.file_name());
        let kind = entry.file_type().with_context(context)?;
        if kind.is_dir() {
            let nested = files_under(&entry.path())?;
            files.extend(nested.into_iter().map(|file| name.join(file)));
        } else if kind.is_file() {
            files.push(name);
        }
    }
    files.sort();
    Ok(files)
}

pub fn copy(from: &Path, to: &Path, mode: u32) -> Result<()> {
    let parent = to.parent().context("an install path has no parent")?;
    fs::create_dir_all(parent).with_context(|| format!("failed to create {}", parent.display()))?;
    fs::copy(from, to)
        .with_context(|| format!("failed to copy {} to {}", from.display(), to.display()))?;
    fs::set_permissions(to, fs::Permissions::from_mode(mode))
        .with_context(|| format!("failed to set the mode of {}", to.display()))
}
