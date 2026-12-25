//! The files of a game on the disk. Nothing is reached through a link.

use std::collections::BTreeMap;
use std::fs::{self, File, Metadata};
use std::io::{self, Write as _};
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;

use hearth_save::{Contents, Digest, Entry};
use rustix::fs::{CWD, Mode, OFlags, openat};
use tracing::warn;

use crate::disk;

/// A file being written, until it takes its name.
pub(super) const NEW: &str = "hearth.new";

/// Opens the file at `path` below `root`, neither it nor a directory on the way being a link.
pub(super) fn open(root: &Path, path: &str, flags: OFlags) -> io::Result<File> {
    let directory = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut at = openat(CWD, root, directory, Mode::empty())?;
    let (parents, name) = match path.rsplit_once('/') {
        Some((parents, name)) => (Some(parents), name),
        None => (None, path),
    };
    for parent in parents.iter().flat_map(|parents| parents.split('/')) {
        at = openat(&at, parent, directory, Mode::empty())?;
    }
    // Not to wait on a pipe that someone put there.
    let flags = flags | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let file = File::from(openat(&at, name, flags, Mode::from_raw_mode(0o666))?);
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a plain file",
        ))
    }
}

/// Puts a file called `name` in `directory` durably, whole or not at all.
pub(super) fn write(directory: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let new = directory.join(NEW);
    remove_file(&new)?;
    let mut file = File::create_new(&new)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    disk::put(&new, &directory.join(name))
}

/// Deletes a file that may not be there.
pub(super) fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Deletes a directory that may not be there, and all that it holds.
pub(super) fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Bytes of the disk that deleting `path` gives back: not those of a file that another
/// version of the game has too.
pub(super) fn taken(path: &Path) -> io::Result<u64> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() {
        return Ok(match metadata.nlink() {
            1 => metadata.blocks() * 512,
            _ => 0,
        });
    }
    fs::read_dir(path)?.try_fold(0, |bytes, entry| Ok(bytes + taken(&entry?.path())?))
}

/// The files of a game, with the digest and the size of each.
pub(super) fn files(contents: &Contents) -> impl Iterator<Item = (&str, Digest, u64)> {
    contents.entries().filter_map(|(path, entry)| match entry {
        Entry::File { digest, size, .. } => Some((path, *digest, *size)),
        _ => None,
    })
}

pub(super) fn directories(contents: &Contents) -> impl Iterator<Item = &str> {
    contents
        .entries()
        .filter(|(_, entry)| matches!(entry, Entry::Directory { .. }))
        .map(|(path, _)| path)
}

/// Whether every directory of the game is there.
pub(super) fn has_directories(root: &Path, contents: &Contents) -> bool {
    directories(contents)
        .all(|path| fs::symlink_metadata(root.join(path)).is_ok_and(|found| found.is_dir()))
}

/// When each file of the game last changed.
pub(super) fn dates(root: &Path, contents: &Contents) -> io::Result<BTreeMap<String, u64>> {
    files(contents)
        .map(|(path, ..)| {
            let metadata = fs::symlink_metadata(root.join(path))?;
            Ok((path.to_owned(), date(&metadata)))
        })
        .collect()
}

/// When a file last changed, in nanoseconds since 1970.
pub(super) fn date(metadata: &Metadata) -> u64 {
    let seconds = u64::try_from(metadata.mtime()).unwrap_or(0);
    let nanoseconds = u64::try_from(metadata.mtime_nsec()).unwrap_or(0);
    seconds
        .saturating_mul(1_000_000_000)
        .saturating_add(nanoseconds)
}

/// Whether the file at `path` below `root` has these bytes. One that cannot be read has not.
pub(super) fn has_digest(root: &Path, path: &str, digest: Digest, size: u64) -> bool {
    match open(root, path, OFlags::RDONLY).and_then(Digest::of_reader) {
        Ok(found) if found == (digest, size) => true,
        Ok(_) => {
            warn!(root = %root.display(), path, "a file does not have its digest");
            false
        }
        Err(error) => {
            warn!(root = %root.display(), path, %error, "a file cannot be read");
            false
        }
    }
}

/// Whether everything of the game is there with its digest. Reads all of it.
pub(super) fn is_intact(root: &Path, contents: &Contents) -> bool {
    has_directories(root, contents)
        && files(contents).all(|(path, digest, size)| has_digest(root, path, digest, size))
}
