//! Writing files so that a power cut leaves the old state or the new one.

use std::fs::{self, File};
use std::io;
use std::path::Path;

/// Bytes of the disk that the service leaves free.
pub(crate) const RESERVE: u64 = 1 << 30;

/// Makes the names in `directory` durable.
pub(crate) fn sync_dir(directory: &Path) -> io::Result<()> {
    File::open(directory)?.sync_all()
}

/// Gives the finished and synced file or directory `from` its name `to`, durably. Both are
/// on the same file system.
pub(crate) fn put(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)?;
    match to.parent() {
        Some(parent) => sync_dir(parent),
        None => Ok(()),
    }
}

/// Bytes that can still be written on the file system of `path`, the reserve left out.
pub(crate) fn room(path: &Path) -> io::Result<u64> {
    let space = rustix::fs::statvfs(path)?;
    Ok(space
        .f_bavail
        .saturating_mul(space.f_frsize)
        .saturating_sub(RESERVE))
}
