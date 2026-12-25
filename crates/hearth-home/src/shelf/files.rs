//! Reading files of the directory without leaving it.

use std::fs::{self, File, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path};
use std::time::{Duration, SystemTime};

use rustix::fs::{AtFlags, CWD, Mode, OFlags, StatxFlags, openat, statx};

/// What tells that a file is as it was. The time of the last change of its inode moves with
/// every write and every replacement, even one that keeps the date of its source. The number
/// of the inode is left out: some network shares give another at each mount.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Stamp {
    pub size: u64,
    /// In nanoseconds, as the file system dates it.
    pub modified: i64,
    pub changed: i64,
}

impl Stamp {
    pub(super) fn of(metadata: &Metadata) -> Self {
        let nanoseconds = |seconds: i64, rest: i64| seconds.wrapping_mul(1_000_000_000) + rest;
        Self {
            size: metadata.size(),
            modified: nanoseconds(metadata.mtime(), metadata.mtime_nsec()),
            changed: nanoseconds(metadata.ctime(), metadata.ctime_nsec()),
        }
    }
}

/// Opens the file at `path` below `directory`. No link is followed but `directory` itself, so
/// that nothing outside can be read, even if a name is replaced meanwhile.
pub(super) fn open(directory: &Path, path: &Path) -> io::Result<File> {
    let kind = OFlags::RDONLY | OFlags::CLOEXEC;
    let mut at = openat(CWD, directory, kind | OFlags::DIRECTORY, Mode::empty())?;
    let mut names = path.components().peekable();
    while let Some(name) = names.next() {
        let Component::Normal(name) = name else {
            break;
        };
        let kind = kind | OFlags::NOFOLLOW;
        if names.peek().is_some() {
            at = openat(&at, name, kind | OFlags::DIRECTORY, Mode::empty())?;
            continue;
        }
        // Without waiting, should a pipe have taken its place.
        let file = File::from(openat(&at, name, kind | OFlags::NONBLOCK, Mode::empty())?);
        if file.metadata()?.is_file() {
            return Ok(file);
        }
        break;
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("{} is not a file of the directory", path.display()),
    ))
}

/// When the file at `path` was created there, or was last written if the file system does not
/// say.
pub(super) fn added(path: &Path) -> io::Result<SystemTime> {
    // The standard library does not tell the first with musl.
    let created = statx(CWD, path, AtFlags::SYMLINK_NOFOLLOW, StatxFlags::BTIME)
        .ok()
        .filter(|status| status.stx_mask & StatxFlags::BTIME.bits() != 0)
        .and_then(|status| {
            let since = u64::try_from(status.stx_btime.tv_sec).ok()?;
            SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(since))
        });
    match created {
        Some(created) => Ok(created),
        None => fs::symlink_metadata(path)?.modified(),
    }
}
