//! The directories a program is put together from
//! ([ADR 0041](../../../docs/adr/0041-recipes.md#installing)).
//!
//! What an archive held is checked before anything else looks at it, and no directory is
//! entered through a link, so that an archive never decides where a file goes.

use std::fs::{self, DirEntry, Metadata, Permissions};
use std::io;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Component, Path, PathBuf};

/// Modes of what is installed ([ADR 0020](../../../docs/adr/0020-offline-first-and-player-engines.md)).
const DIRECTORY: u32 = 0o755;
const PROGRAM: u32 = 0o755;
const FILE: u32 = 0o644;

/// What a directory holds, itself left out.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct Contents {
    pub bytes: u64,
    pub entries: u64,
}

impl Contents {
    fn add(&mut self, metadata: &Metadata) {
        self.entries += 1;
        if metadata.is_file() {
            self.bytes = self.bytes.saturating_add(bytes_of(metadata));
        }
    }
}

/// The size of a file, or the space it takes when a program reserved more for it than its
/// content and what the file system adds.
fn bytes_of(file: &Metadata) -> u64 {
    let size = file.len();
    let taken = file.blocks().saturating_mul(512);
    let added = size / 256 + 2 * file.blksize();
    if taken > size.saturating_add(added) {
        taken
    } else {
        size
    }
}

/// What to do of a directory that cannot be read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Unreadable {
    Fail,
    /// Something else will look at it.
    LeaveOut,
}

/// Measures what is in `directory`, which a program may be filling: what is gone meanwhile
/// is left out.
pub(crate) fn measure(directory: &Path, unreadable: Unreadable) -> io::Result<Contents> {
    let mut contents = Contents::default();
    let mut pending = vec![directory.to_owned()];
    while let Some(directory) = pending.pop() {
        let entries = match fs::read_dir(directory) {
            Err(error)
                if error.kind() == io::ErrorKind::PermissionDenied
                    && unreadable == Unreadable::LeaveOut =>
            {
                continue;
            }
            entries => unless_gone(entries)?,
        };
        for entry in entries.into_iter().flatten() {
            let entry = entry?;
            let Some(metadata) = unless_gone(entry.metadata())? else {
                continue;
            };
            contents.add(&metadata);
            if metadata.is_dir() {
                pending.push(entry.path());
            }
        }
    }
    Ok(contents)
}

fn unless_gone<T>(found: io::Result<T>) -> io::Result<Option<T>> {
    match found {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        found => found.map(Some),
    }
}

/// Why a tree cannot be installed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Refusal {
    #[error("{}: {error}", .path.display())]
    Io { path: PathBuf, error: io::Error },
    #[error("{} is neither a file, a directory nor a link", .0.display())]
    Special(PathBuf),
    #[error("{} is a link that may lead out of its directory", .0.display())]
    Link(PathBuf),
    #[error("{} is there twice", .0.display())]
    Twice(PathBuf),
}

type Result<T> = std::result::Result<T, Refusal>;

trait At<T> {
    fn at(self, path: &Path) -> Result<T>;
}

impl<T, E: Into<io::Error>> At<T> for std::result::Result<T, E> {
    fn at(self, path: &Path) -> Result<T> {
        self.map_err(|error| Refusal::Io {
            path: path.to_owned(),
            error: error.into(),
        })
    }
}

/// Checks everything in `root`, which an archive filled, and gives it the modes of what is
/// installed. Returns what it holds.
pub(crate) fn settle(root: &Path) -> Result<Contents> {
    let mut contents = Contents::default();
    let mut pending = vec![(root.to_owned(), 0)];
    while let Some((directory, depth)) = pending.pop() {
        set_mode(&directory, DIRECTORY)?;
        for entry in entries(&directory)? {
            let path = entry.path();
            let metadata = entry.metadata().at(&path)?;
            contents.add(&metadata);
            if metadata.is_dir() {
                pending.push((path, depth + 1));
            } else if metadata.is_file() {
                let is_program = metadata.permissions().mode() & 0o111 != 0;
                set_mode(&path, if is_program { PROGRAM } else { FILE })?;
            } else if metadata.is_symlink() {
                let target = fs::read_link(&path).at(&path)?;
                if !stays_within(&target, depth) {
                    return Err(Refusal::Link(path));
                }
            } else {
                return Err(Refusal::Special(path));
            }
        }
    }
    Ok(contents)
}

/// Whether a link to `target`, `depth` directories below a root, stays below that root
/// whatever the other links there are, if they all do. Past a name, `..` leaves the
/// directory that a link of that name leads to, which can be any.
fn stays_within(target: &Path, depth: usize) -> bool {
    let mut up = 0;
    let mut named = false;
    for component in target.components() {
        match component {
            Component::ParentDir if !named => up += 1,
            Component::Normal(_) => named = true,
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    up <= depth
}

/// The directory `path` below `root`, whose names are plain, if it is there and no link leads
/// to it.
pub(crate) fn find(root: &Path, path: &str) -> Option<PathBuf> {
    let mut directory = root.to_owned();
    for name in names(path) {
        directory.push(name);
        if !fs::symlink_metadata(&directory).ok()?.is_dir() {
            return None;
        }
    }
    Some(directory)
}

/// The directory `path` below `root`, whose names are plain, with those that are missing
/// created.
pub(crate) fn create(root: &Path, path: &str) -> Result<PathBuf> {
    let mut directory = root.to_owned();
    for name in names(path) {
        directory.push(name);
        match kind(&directory)? {
            Some(Kind::Directory) => {}
            Some(Kind::Other) => return Err(Refusal::Twice(directory)),
            None => {
                fs::create_dir(&directory).at(&directory)?;
                set_mode(&directory, DIRECTORY)?;
            }
        }
    }
    Ok(directory)
}

fn names(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|name| !name.is_empty())
}

/// Moves everything in `from` into the directory `to`. They may share directories, and
/// nothing else.
pub(crate) fn merge(from: &Path, to: &Path) -> Result<()> {
    let mut pending = vec![(from.to_owned(), to.to_owned())];
    while let Some((from, to)) = pending.pop() {
        for entry in entries(&from)? {
            let (path, target) = (entry.path(), to.join(entry.file_name()));
            match kind(&target)? {
                None => fs::rename(&path, &target).at(&target)?,
                Some(Kind::Directory) if entry.file_type().at(&path)?.is_dir() => {
                    pending.push((path, target));
                }
                Some(_) => return Err(Refusal::Twice(target)),
            }
        }
    }
    Ok(())
}

/// Splits the path of a file into that of its directory and its name.
pub(crate) fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

/// Moves the file `from` to `path` below `root`, over a file or a link already there.
pub(crate) fn put(from: &Path, root: &Path, path: &str) -> Result<()> {
    let (directory, name) = split(path);
    let target = create(root, directory)?.join(name);
    if let Some(Kind::Directory) = kind(&target)? {
        return Err(Refusal::Twice(target));
    }
    fs::rename(from, &target).at(&target)
}

/// Gives a file of the recipe or of the player the mode of what is installed.
pub(crate) fn set_file_mode(path: &Path, is_program: bool) -> Result<()> {
    set_mode(path, if is_program { PROGRAM } else { FILE })
}

/// Gives a directory the mode of what is installed.
pub(crate) fn set_directory_mode(path: &Path) -> Result<()> {
    set_mode(path, DIRECTORY)
}

enum Kind {
    Directory,
    Other,
}

/// What is at `path`, a link not being followed.
fn kind(path: &Path) -> Result<Option<Kind>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => Ok(Some(Kind::Directory)),
        Ok(_) => Ok(Some(Kind::Other)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).at(path),
    }
}

fn entries(directory: &Path) -> Result<Vec<DirEntry>> {
    fs::read_dir(directory)
        .and_then(Iterator::collect)
        .at(directory)
}

fn set_mode(path: &Path, mode: u32) -> Result<()> {
    fs::set_permissions(path, Permissions::from_mode(mode)).at(path)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixListener;

    use super::*;

    type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

    fn write(root: &Path, path: &str, mode: u32) -> io::Result<()> {
        let path = root.join(path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, "abc")?;
        fs::set_permissions(path, Permissions::from_mode(mode))
    }

    #[test]
    fn space_that_a_file_reserves_counts() -> TestResult {
        let root = tempfile::tempdir()?;
        let file = fs::File::create(root.path().join("large"))?;
        let keep = rustix::fs::FallocateFlags::KEEP_SIZE;
        rustix::fs::fallocate(&file, keep, 0, 1 << 20)?;
        assert!(measure(root.path(), Unreadable::Fail)?.bytes >= 1 << 20);
        Ok(())
    }

    #[test]
    fn a_link_never_leads_out() {
        for (target, depth) in [
            ("lib", 0),
            ("./lib/a", 0),
            ("../lib", 1),
            ("../../usr/lib/a", 2),
        ] {
            assert!(stays_within(Path::new(target), depth), "{target}");
        }
        for (target, depth) in [
            ("/etc", 5),
            ("..", 0),
            ("../../lib", 1),
            // Out, when `lib` is a link to the root.
            ("lib/../../etc", 1),
        ] {
            assert!(!stays_within(Path::new(target), depth), "{target}");
        }
    }

    #[test]
    fn what_an_archive_held_is_measured_and_gets_plain_modes() -> TestResult {
        let root = tempfile::tempdir()?;
        write(root.path(), "bin/quest", 0o4711)?;
        write(root.path(), "data/quest.dat", 0o200)?;
        symlink("../bin/quest", root.path().join("data/start"))?;
        fs::set_permissions(root.path().join("data"), Permissions::from_mode(0o300))?;
        let contents = settle(root.path())?;
        assert_eq!((contents.bytes, contents.entries), (6, 5));
        assert_eq!(measure(root.path(), Unreadable::Fail)?, contents);
        for (path, mode) in [
            ("bin/quest", 0o755),
            ("data/quest.dat", 0o644),
            ("data", 0o755),
        ] {
            let found = fs::metadata(root.path().join(path))?.permissions().mode();
            assert_eq!(found & 0o7777, mode, "{path}");
        }
        Ok(())
    }

    #[test]
    fn a_link_out_and_a_socket_are_refused() -> TestResult {
        let root = tempfile::tempdir()?;
        symlink("/etc", root.path().join("etc"))?;
        assert!(matches!(settle(root.path()), Err(Refusal::Link(_))));
        let root = tempfile::tempdir()?;
        let _listener = UnixListener::bind(root.path().join("socket"))?;
        assert!(matches!(settle(root.path()), Err(Refusal::Special(_))));
        Ok(())
    }

    #[test]
    fn trees_share_directories_alone() -> TestResult {
        let place = tempfile::tempdir()?;
        let [a, b, c, d, all] = ["a", "b", "c", "d", "all"].map(|name| place.path().join(name));
        write(&a, "data/one", 0o644)?;
        write(&b, "data/two", 0o644)?;
        write(&c, "data/two/three", 0o644)?;
        fs::create_dir(&d)?;
        symlink("data", d.join("data"))?;
        fs::create_dir(&all)?;
        merge(&a, &all)?;
        merge(&b, &all)?;
        assert_eq!(measure(&all, Unreadable::Fail)?.entries, 3);
        assert!(matches!(merge(&c, &all), Err(Refusal::Twice(_))));
        assert!(matches!(merge(&d, &all), Err(Refusal::Twice(_))));
        Ok(())
    }

    #[test]
    fn nothing_is_put_through_a_link() -> TestResult {
        let place = tempfile::tempdir()?;
        let root = place.path().join("root");
        write(place.path(), "new", 0o644)?;
        write(&root, "real/file", 0o644)?;
        symlink("real", root.join("link"))?;
        symlink("real/file", root.join("name"))?;
        let new = place.path().join("new");
        assert!(matches!(
            put(&new, &root, "link/file"),
            Err(Refusal::Twice(_))
        ));
        assert!(matches!(put(&new, &root, "real"), Err(Refusal::Twice(_))));
        assert_eq!(find(&root, "link"), None);
        assert_eq!(find(&root, "real"), Some(root.join("real")));
        // The link gives way, not what it leads to.
        put(&new, &root, "name")?;
        assert!(fs::symlink_metadata(root.join("name"))?.is_file());
        assert!(root.join("real/file").exists());
        Ok(())
    }
}
