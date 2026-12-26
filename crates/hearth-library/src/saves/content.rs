//! What a save directory holds, to compare it and to copy it whole.
//!
//! Beside the files and the directories of a game there are links, and what overlays leave to
//! hide a file or a directory of the layer below. At the top, a name that begins with a point
//! is a record of the library's, and `<layer>.work` is the kernel's: neither is content.

use std::ffi::OsStr;
use std::fs::{self, DirEntry, File, FileType, Permissions};
use std::io::{self, BufRead as _, BufReader};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _, PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rustix::buffer::spare_capacity;
use rustix::fs::{
    AtFlags, CWD, Mode, Timespec, Timestamps, UTIME_OMIT, XattrFlags, lgetxattr, llistxattr,
    mknodat, setxattr, utimensat,
};
use rustix::io::Errno;
use sha2::{Digest as _, Sha256};

/// How overlays with the option `userxattr` mark a directory that hides the one below it.
const OPAQUE: &str = "user.overlay.opaque";
const OVERLAY: &str = "user.overlay.";
/// The most that the kernel gives of the names of attributes, and of the value of one.
const ATTRIBUTES_MAX: usize = 64 * 1024;
const OPAQUE_VALUE: &[u8] = b"y";

const WORK_SUFFIX: &[u8] = b".work";

/// A save as it was read.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct SaveState {
    /// SHA-256 of its content, in hexadecimal.
    pub digest: String,
    /// When a file was last written.
    pub written: SystemTime,
}

enum Kind {
    Directory,
    File,
    Link,
    /// What hides a file of the layer below.
    Whiteout,
}

impl Kind {
    /// `None` for what is no part of a save, such as a socket.
    fn of(entry: &DirEntry, kind: FileType) -> io::Result<Option<Self>> {
        Ok(if kind.is_dir() {
            Some(Self::Directory)
        } else if kind.is_file() {
            Some(Self::File)
        } else if kind.is_symlink() {
            Some(Self::Link)
        } else if kind.is_char_device() && entry.metadata()?.rdev() == 0 {
            Some(Self::Whiteout)
        } else {
            None
        })
    }
}

/// The save in `save_dir`; `None` when no game wrote anything there. What cannot be read is an
/// error, and never a missing save.
pub(super) fn read(save_dir: &Path) -> io::Result<Option<SaveState>> {
    let mut hasher = Sha256::new();
    let mut written = None;
    let mut pending = match list(save_dir, true) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        listed => listed?,
    };
    while let Some((path, kind)) = pending.pop() {
        if is_record(save_dir, &path) {
            continue;
        }
        let mut part = |tag: &[u8], content: &[u8]| {
            hasher.update(tag);
            hasher.update((content.len() as u64).to_le_bytes());
            hasher.update(content);
        };
        let name = path.strip_prefix(save_dir).unwrap_or(&path);
        part(b"name", name.as_os_str().as_bytes());
        match kind {
            Kind::Directory => {
                part(
                    if is_opaque(&path)? {
                        b"opaque"
                    } else {
                        b"directory"
                    },
                    b"",
                );
                pending.extend(list(&path, false)?);
                continue;
            }
            Kind::File => part(b"file", &file_digest(&path)?),
            Kind::Link => part(b"link", fs::read_link(&path)?.as_os_str().as_bytes()),
            Kind::Whiteout => part(b"hidden", b""),
        }
        let modified = fs::symlink_metadata(&path)?.modified()?;
        written = Some(written.map_or(modified, |latest: SystemTime| latest.max(modified)));
    }
    Ok(written.map(|written| SaveState {
        digest: hexadecimal(&hasher.finalize()),
        written,
    }))
}

/// Copies the save directory `from`, its records included, to the new directory `to`.
pub(super) fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let mut modes = Vec::new();
    let mut pending = vec![(from.to_owned(), to.to_owned())];
    while let Some((from_dir, to_dir)) = pending.pop() {
        fs::create_dir(&to_dir)?;
        copy_attributes(&from_dir, &to_dir)?;
        modes.push((to_dir.clone(), fs::metadata(&from_dir)?.permissions()));
        for (path, kind) in list(&from_dir, from_dir == from)? {
            let target = to_dir.join(path.file_name().unwrap_or_default());
            match kind {
                Kind::Directory => pending.push((path.clone(), target.clone())),
                Kind::File => {
                    fs::copy(&path, &target)?;
                    copy_attributes(&path, &target)?;
                }
                Kind::Link => symlink(fs::read_link(&path)?, &target)?,
                Kind::Whiteout => mknodat(
                    CWD,
                    &target,
                    rustix::fs::FileType::CharacterDevice,
                    Mode::empty(),
                    0,
                )?,
            }
            if !matches!(kind, Kind::Directory) {
                copy_date(&path, &target)?;
            }
        }
    }
    // The inner ones first, since one may close the others.
    for (dir, mode) in modes.into_iter().rev() {
        fs::set_permissions(dir, mode)?;
    }
    let_move(to)
}

/// Copies what a game added to a file or a directory, such as the attributes that Wine keeps,
/// and leaves what an overlay noted for itself.
fn copy_attributes(from: &Path, to: &Path) -> io::Result<()> {
    let mut names = Vec::with_capacity(ATTRIBUTES_MAX);
    match llistxattr(from, spare_capacity(&mut names)) {
        Err(Errno::OPNOTSUPP) => return Ok(()),
        listed => listed?,
    };
    let names = names.split(|byte| *byte == 0).filter(|name| {
        *name == OPAQUE.as_bytes()
            || name.starts_with(b"user.") && !name.starts_with(OVERLAY.as_bytes())
    });
    let mut names = names.peekable();
    if names.peek().is_none() {
        return Ok(());
    }
    let permissions = fs::metadata(to)?.permissions();
    let_move(to)?;
    for name in names {
        let mut value = Vec::with_capacity(ATTRIBUTES_MAX);
        lgetxattr(from, name, spare_capacity(&mut value))?;
        setxattr(to, name, &value, XattrFlags::empty())?;
    }
    fs::set_permissions(to, permissions)
}

fn copy_date(from: &Path, to: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(from)?;
    let dates = Timestamps {
        last_access: Timespec {
            tv_sec: 0,
            tv_nsec: UTIME_OMIT,
        },
        last_modification: Timespec {
            tv_sec: metadata.mtime(),
            tv_nsec: metadata.mtime_nsec(),
        },
    };
    Ok(utimensat(CWD, to, &dates, AtFlags::SYMLINK_NOFOLLOW)?)
}

/// Lets `save_dir` move to another parent, which writes in it.
pub(super) fn let_move(save_dir: &Path) -> io::Result<()> {
    let mode = fs::metadata(save_dir)?.permissions().mode();
    fs::set_permissions(save_dir, Permissions::from_mode(mode | 0o700))
}

/// What `directory` holds, sorted by name, the last name first.
fn list(directory: &Path, is_top: bool) -> io::Result<Vec<(PathBuf, Kind)>> {
    let mut listed = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if is_top && entry.file_name().as_bytes().ends_with(WORK_SUFFIX) {
            continue;
        }
        if let Some(kind) = Kind::of(&entry, entry.file_type()?)? {
            listed.push((entry.path(), kind));
        }
    }
    listed.sort_by(|(one, _), (other, _)| other.cmp(one));
    Ok(listed)
}

pub(super) fn is_record(save_dir: &Path, path: &Path) -> bool {
    let name = path.file_name().map_or(&b""[..], OsStr::as_bytes);
    path.parent() == Some(save_dir) && name.starts_with(b".")
}

fn is_opaque(directory: &Path) -> io::Result<bool> {
    let mut value = [0; OPAQUE_VALUE.len()];
    match lgetxattr(directory, OPAQUE, &mut value) {
        Ok(length) => Ok(value.get(..length) == Some(OPAQUE_VALUE)),
        Err(Errno::NODATA | Errno::RANGE | Errno::OPNOTSUPP) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn file_digest(path: &Path) -> io::Result<[u8; 32]> {
    let mut hasher = Sha256::new();
    let mut file = BufReader::new(File::open(path)?);
    loop {
        let part = file.fill_buf()?;
        if part.is_empty() {
            return Ok(hasher.finalize().into());
        }
        hasher.update(part);
        let read = part.len();
        file.consume(read);
    }
}

fn hexadecimal(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_copy_is_the_same_save_down_to_what_an_overlay_hides() -> TestResult {
        let root = tempfile::tempdir()?;
        let path = |name: &str| root.path().join(name);
        fs::create_dir_all(path("save/game/deep"))?;
        fs::create_dir_all(path("save/game/empty"))?;
        fs::create_dir_all(path("save/game.work/work"))?;
        fs::write(path("save/game/deep/slot"), "1")?;
        fs::set_permissions(path("save/game/deep/slot"), Permissions::from_mode(0o444))?;
        fs::write(path("save/game").join(OsStr::from_bytes(b"\xff")), "")?;
        fs::write(path("save/.record"), "one")?;
        let attribute = "user.DOSATTRIB";
        let slot = path("save/game/deep/slot");
        fs::set_permissions(&slot, Permissions::from_mode(0o644))?;
        setxattr(&slot, attribute, b"0x2", XattrFlags::empty())?;
        fs::set_permissions(&slot, Permissions::from_mode(0o444))?;
        symlink("/nowhere", path("save/game/link"))?;
        let whole = read(&path("save"))?.ok_or("no save")?;

        let hidden = path("save/game/hidden");
        let device = rustix::fs::FileType::CharacterDevice;
        mknodat(CWD, &hidden, device, Mode::empty(), 0)?;
        let changed = read(&path("save"))?.ok_or("no save")?;
        assert_ne!(changed.digest, whole.digest);
        fs::set_permissions(path("save/game/deep"), Permissions::from_mode(0o555))?;

        copy(&path("save"), &path("copy"))?;
        assert_eq!(read(&path("copy"))?, Some(changed.clone()));
        assert_eq!(fs::read(path("copy/.record"))?, b"one");
        assert!(!path("copy/game.work").exists());
        let slot = path("copy/game/deep/slot");
        let mut value = [0; 3];
        lgetxattr(&slot, attribute, &mut value)?;
        assert_eq!(&value, b"0x2");
        assert_eq!(fs::metadata(&slot)?.permissions().mode() & 0o777, 0o444);

        fs::write(path("save/.record"), "two")?;
        assert_eq!(read(&path("save"))?, Some(changed.clone()));
        fs::remove_dir(path("save/game/empty"))?;
        let changed_again = read(&path("save"))?.ok_or("no save")?;
        assert_ne!(changed_again.digest, changed.digest);
        Ok(())
    }

    #[test]
    fn nothing_written_is_no_save_and_what_cannot_be_read_is_an_error() -> TestResult {
        let root = tempfile::tempdir()?;
        let save = root.path().join("save");
        assert_eq!(read(&save)?, None);
        fs::create_dir_all(save.join("core"))?;
        fs::write(save.join(".record"), "")?;
        assert_eq!(read(&save)?, None);
        fs::remove_dir_all(&save)?;
        fs::write(&save, "")?;
        assert!(read(&save).is_err());
        Ok(())
    }
}
