//! Putting two layers of overlayfs together as one, with hard links
//! ([ADR 0055](../../../docs/adr/0055-updates-and-add-ons-of-imported-games.md#one-state-and-the-previous-one)).
//!
//! What hides a file is kept, since another layer below may have that file: a whiteout is a
//! character device numbered 0, and a directory that hides the one below it is marked, as the
//! option `userxattr` of overlayfs has them.

use std::ffi::OsString;
use std::fs::{self, FileType, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use rustix::fs::{XattrFlags, lgetxattr, setxattr};
use rustix::io::Errno;

const OPAQUE: &str = "user.overlay.opaque";
const OPAQUE_VALUE: &[u8] = b"y";

/// Access to a directory while it is filled.
const FILLED: u32 = 0o700;

/// Makes the directory `into` of the layer `lower` with the layer `upper` over it. Its files
/// are theirs, which must never be written again. A directory that cannot be read stays empty,
/// as it is to a program.
pub(crate) fn stack(lower: &Path, upper: &Path, into: &Path) -> io::Result<()> {
    merge(Some(lower), Some(upper), into)
}

/// Makes the directory `into` of the files of `from`, which must never be written again.
pub(crate) fn link(from: &Path, into: &Path) -> io::Result<()> {
    merge(Some(from), None, into)
}

/// A directory to make, of one of each layer.
struct Pair {
    lower: Option<PathBuf>,
    upper: Option<PathBuf>,
    into: PathBuf,
    /// Whether it hides the directory of a layer below both.
    is_opaque: bool,
}

fn merge(lower: Option<&Path>, upper: Option<&Path>, into: &Path) -> io::Result<()> {
    let mut modes = Vec::new();
    let mut pending = vec![Pair {
        lower: lower.map(Path::to_owned),
        upper: upper.map(Path::to_owned),
        into: into.to_owned(),
        is_opaque: false,
    }];
    while let Some(pair) = pending.pop() {
        let Some(shown) = pair.upper.as_ref().or(pair.lower.as_ref()) else {
            continue;
        };
        fs::create_dir(&pair.into)?;
        modes.push((
            pair.into.clone(),
            fs::symlink_metadata(shown)?.permissions(),
        ));
        fs::set_permissions(&pair.into, Permissions::from_mode(FILLED))?;
        if pair.is_opaque {
            setxattr(&pair.into, OPAQUE, OPAQUE_VALUE, XattrFlags::empty())?;
        }
        if let Some(upper) = &pair.upper {
            for (name, kind) in entries(upper)? {
                let (from, into) = (upper.join(&name), pair.into.join(&name));
                if !kind.is_dir() {
                    fs::hard_link(from, into)?;
                    continue;
                }
                let is_opaque = is_opaque(&from)?;
                let below = match pair.lower.as_ref().map(|lower| lower.join(&name)) {
                    Some(below) => kind_of(&below)?.map(|kind| (kind, below)),
                    None => None,
                };
                pending.push(match below {
                    Some((kind, below)) if kind.is_dir() => Pair {
                        is_opaque: is_opaque || self::is_opaque(&below)?,
                        lower: (!is_opaque).then_some(below),
                        upper: Some(from),
                        into,
                    },
                    // A file, or what hides the directory of a layer below.
                    below => Pair {
                        lower: None,
                        upper: Some(from),
                        into,
                        is_opaque: is_opaque || below.is_some(),
                    },
                });
            }
        }
        if let Some(lower) = &pair.lower {
            for (name, kind) in entries(lower)? {
                let (from, into) = (lower.join(&name), pair.into.join(&name));
                if let Some(upper) = &pair.upper
                    && kind_of(&upper.join(&name))?.is_some()
                {
                    continue;
                }
                if kind.is_dir() {
                    pending.push(Pair {
                        is_opaque: is_opaque(&from)?,
                        lower: Some(from),
                        upper: None,
                        into,
                    });
                } else {
                    fs::hard_link(from, into)?;
                }
            }
        }
    }
    // The inner ones first, since one may close the others.
    for (dir, mode) in modes.into_iter().rev() {
        fs::set_permissions(dir, mode)?;
    }
    Ok(())
}

/// What the directory `dir` holds; nothing when it is closed.
fn entries(dir: &Path) -> io::Result<Vec<(OsString, FileType)>> {
    let entries = match fs::read_dir(dir) {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => return Ok(Vec::new()),
        entries => entries?,
    };
    entries
        .map(|entry| {
            let entry = entry?;
            Ok((entry.file_name(), entry.file_type()?))
        })
        .collect()
}

/// `None` when nothing is at `path`, or its directory is closed.
fn kind_of(path: &Path) -> io::Result<Option<FileType>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata.file_type())),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn is_opaque(dir: &Path) -> io::Result<bool> {
    let mut value = [0; OPAQUE_VALUE.len()];
    match lgetxattr(dir, OPAQUE, &mut value) {
        Ok(length) => Ok(value.get(..length) == Some(OPAQUE_VALUE)),
        Err(Errno::NODATA | Errno::RANGE | Errno::OPNOTSUPP | Errno::ACCESS) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};

    use rustix::fs::{CWD, FileType as Node, Mode, mknodat};

    use super::*;

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    fn write(dir: &Path, files: &[&str]) -> TestResult {
        for file in files {
            let path = dir.join(file);
            fs::create_dir_all(path.parent().ok_or("no parent")?)?;
            fs::write(path, dir.file_name().ok_or("no name")?.as_encoded_bytes())?;
        }
        Ok(())
    }

    fn hide(path: &Path) -> TestResult {
        fs::create_dir_all(path.parent().ok_or("no parent")?)?;
        Ok(mknodat(CWD, path, Node::CharacterDevice, Mode::empty(), 0)?)
    }

    fn make_opaque(dir: &Path) -> TestResult {
        fs::create_dir_all(dir)?;
        Ok(setxattr(dir, OPAQUE, OPAQUE_VALUE, XattrFlags::empty())?)
    }

    /// Every path below `dir`, with what it is: the layer of a file, or how a directory or a
    /// whiteout hides.
    fn listed(dir: &Path) -> TestResult<Vec<String>> {
        let mut found = Vec::new();
        let mut pending = vec![dir.to_owned()];
        while let Some(folder) = pending.pop() {
            for entry in fs::read_dir(folder)? {
                let (entry, path) = entry.map(|entry| (entry.file_type(), entry.path()))?;
                let kind = entry?;
                let what = if kind.is_dir() {
                    pending.push(path.clone());
                    if !is_opaque(&path)? {
                        continue;
                    }
                    "opaque".to_owned()
                } else if kind.is_char_device() {
                    "hidden".to_owned()
                } else {
                    fs::read_to_string(&path)?
                };
                found.push(format!("{} {what}", path.strip_prefix(dir)?.display()));
            }
        }
        found.sort();
        Ok(found)
    }

    #[test]
    fn the_upper_layer_wins_and_what_hides_a_file_stays() -> TestResult {
        let dir = tempfile::tempdir()?;
        let [lower, upper, both] = ["lower", "upper", "both"].map(|name| dir.path().join(name));
        write(
            &lower,
            &[
                "kept",
                "changed",
                "deleted",
                "a/kept",
                "a/changed",
                "replaced/old",
                "file",
                "cleared/old",
            ],
        )?;
        hide(&lower.join("system"))?;
        hide(&lower.join("system folder"))?;
        make_opaque(&lower.join("covers"))?;
        write(&lower, &["covers/old"])?;
        write(
            &upper,
            &[
                "changed",
                "a/changed",
                "a/new",
                "replaced",
                "file/inside",
                "cleared/new",
                "system folder/new",
                "covers/new",
            ],
        )?;
        hide(&upper.join("deleted"))?;
        make_opaque(&upper.join("cleared"))?;

        stack(&lower, &upper, &both)?;

        assert_eq!(
            listed(&both)?,
            [
                "a/changed upper",
                "a/kept lower",
                "a/new upper",
                "changed upper",
                "cleared opaque",
                "cleared/new upper",
                "covers opaque",
                "covers/new upper",
                "covers/old lower",
                "deleted hidden",
                "file opaque",
                "file/inside upper",
                "kept lower",
                "replaced upper",
                "system folder opaque",
                "system folder/new upper",
                "system hidden",
            ]
        );
        let inode = |path: PathBuf| fs::metadata(path).map(|file| file.ino());
        assert_eq!(inode(both.join("a/kept"))?, inode(lower.join("a/kept"))?);
        assert_eq!(inode(both.join("a/new"))?, inode(upper.join("a/new"))?);
        Ok(())
    }

    #[test]
    fn a_linked_tree_keeps_its_modes_and_its_links() -> TestResult {
        let dir = tempfile::tempdir()?;
        let [from, into] = ["from", "into"].map(|name| dir.path().join(name));
        write(&from, &["a/b/file"])?;
        std::os::unix::fs::symlink("nowhere", from.join("a/link"))?;
        fs::set_permissions(from.join("a/b"), Permissions::from_mode(0o500))?;
        make_opaque(&from.join("covers"))?;

        link(&from, &into)?;

        assert_eq!(fs::read_link(into.join("a/link"))?, Path::new("nowhere"));
        let mode = fs::metadata(into.join("a/b"))?.permissions().mode();
        assert_eq!(mode & 0o777, 0o500);
        assert!(is_opaque(&into.join("covers"))?);
        assert_eq!(fs::metadata(into.join("a/b/file"))?.nlink(), 2);
        fs::set_permissions(into.join("a/b"), Permissions::from_mode(0o700))?;
        Ok(fs::set_permissions(
            from.join("a/b"),
            Permissions::from_mode(0o700),
        )?)
    }
}
