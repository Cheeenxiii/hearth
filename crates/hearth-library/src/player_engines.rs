//! The engines that the player brings
//! ([ADR 0020](../../../docs/adr/0020-offline-first-and-player-engines.md#player-engines)):
//! installing one from a drive, removing it, and copying the files it needs.
//!
//! `hearth-games` reads their manifests and runs them. Nothing here looks at what the files
//! of an engine are.

use std::collections::{HashMap, hash_map};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use hearth_games::{
    ENGINE_MANIFEST, Engine, Engines, ManifestError, PlayerEngine, PlayerEngineDirs,
    PlayerEngineError, is_storable,
};
use rustix::fs::{AtFlags, CWD, FileType, Mode, OFlags, ResolveFlags};
use rustix::io::Errno;
use tracing::{error, info, warn};

use crate::format::known_extensions;
use crate::import::{CopyFailure, Failure, ImportEnd, Space, Staging, copy, space};
use crate::interrupt::{DriveReads, Interrupt, Interruption};
use crate::library::{Library, lock, remove_tree, sync_dir};
use crate::limits::{ENTRIES_LIMIT, FILES_RESERVE};
use crate::package::{self, Archive, PackageError};
use crate::programs::NotInstalled;
use crate::scan::{FileName, NotImported, Reason};
use crate::tree;

/// Extension of the files that hold an engine of the player.
pub const ENGINE_EXTENSION: &str = "hearth-engine";

/// Largest total of what such a file holds, in bytes.
const CONTENT_LIMIT: u64 = 4 << 30;

/// The type of a file in its Unix mode.
const TYPE_MASK: u32 = 0o170_000;
const REGULAR: u32 = 0o100_000;

/// A file on a drive that holds an engine.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FoundEngine {
    pub path: PathBuf,
    /// The engine, or why it cannot be installed.
    pub engine: Result<Engine, Reason>,
}

/// What becomes of the data of an engine that is removed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EngineData {
    Kept,
    Deleted,
}

/// What came of the files copied for an engine.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EngineFiles {
    pub end: ImportEnd,
    pub copied: usize,
    pub not_copied: Vec<NotImported>,
}

/// An engine's file, open and checked.
struct EngineFile {
    engine: Engine,
    archive: Archive,
    /// The directories it names, by path.
    directories: Vec<String>,
    files: Vec<Entry>,
    /// How many files and directories it makes.
    entries: u64,
}

struct Entry {
    index: usize,
    path: String,
    size: u64,
    is_program: bool,
}

impl EngineFile {
    fn open(path: &Path, dirs: &PlayerEngineDirs) -> Result<Self, PackageError> {
        let mut archive = package::open(path)?;
        let mut directories = Vec::new();
        let mut files = Vec::new();
        for index in 0..archive.len() {
            let entry = archive.by_index_raw(index).map_err(package::from_zip)?;
            let name = str::from_utf8(entry.name_raw()).map_err(|_| PackageError::Damaged)?;
            if let Some(directory) = name.strip_suffix('/') {
                directories.push(directory.to_owned());
                continue;
            }
            let mode = entry.unix_mode().unwrap_or(REGULAR);
            package::check_readable(&entry)?;
            if !matches!(mode & TYPE_MASK, 0 | REGULAR) {
                return Err(PackageError::Damaged);
            }
            files.push(Entry {
                index,
                path: name.to_owned(),
                size: entry.size(),
                is_program: mode & 0o111 != 0,
            });
        }
        let paths = files.iter().map(|file| file.path.as_str());
        let entries = count_entries(paths, directories.iter().map(String::as_str))
            .ok_or(PackageError::Damaged)?;
        let total = files.iter().map(|file| file.size);
        if total.fold(0, u64::saturating_add) > CONTENT_LIMIT {
            return Err(PackageError::Damaged);
        }

        let text = package::read_manifest(&mut archive, ENGINE_MANIFEST)?;
        let engine = Engine::parse_player(&text, dirs, &known_extensions()).map_err(|error| {
            warn!(path = %path.display(), "player engine refused: {error}");
            match error {
                ManifestError::Player(PlayerEngineError::NeedsNewerHearth) => {
                    PackageError::NeedsNewerHearth
                }
                _ => PackageError::NotRecognised,
            }
        })?;
        let program = engine
            .player()
            .and_then(|player| Path::new(engine.program()).strip_prefix(player.dir()).ok());
        let has_program = files.iter().any(|file| {
            file.is_program && program.is_some_and(|program| program == Path::new(&file.path))
        });
        if !has_program {
            warn!(path = %path.display(), "player engine refused: it lacks its program");
            return Err(PackageError::NotRecognised);
        }
        Ok(Self {
            engine,
            archive,
            directories,
            files,
            entries,
        })
    }

    fn size(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }

    /// Bytes it takes on a storage, directories included.
    fn room(&self, space: &Space) -> u64 {
        let files = self.files.iter().map(|file| space.taken_by(file.size));
        let directories = self.entries - self.files.len() as u64;
        files.fold(
            space.taken_by(1).saturating_mul(directories),
            u64::saturating_add,
        )
    }

    /// Copies everything of the archive, which is at `path`, into `directory`, not synced.
    fn unpack(
        &mut self,
        path: &Path,
        directory: &Path,
        interrupt: &Interrupt,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), NotInstalled> {
        let fail = |failure: CopyFailure| failure.at(path);
        for path in &self.directories {
            tree::create(directory, path)?;
        }
        let mut done = 0;
        for file in &self.files {
            let (parent, name) = tree::split(&file.path);
            let target = tree::create(directory, parent)?.join(name);
            let mut destination =
                File::create_new(&target).map_err(|error| fail(CopyFailure::Write(error)))?;
            let mut source = self
                .archive
                .by_index(file.index)
                .map_err(|error| fail(package::from_zip(error).into()))?;
            let mut progress = |copied| progress(done + copied);
            copy(
                &mut source,
                &mut destination,
                file.size,
                interrupt,
                &mut progress,
            )
            .map_err(fail)?;
            tree::set_file_mode(&target, file.is_program)?;
            done += file.size;
        }
        Ok(())
    }
}

/// How many files and directories these paths make, those they imply included. None if there
/// are too many, or if they cannot be kept together: each names one file or one directory,
/// and is spelled one way wherever it is.
fn count_entries<'a>(
    files: impl Iterator<Item = &'a str>,
    directories: impl Iterator<Item = &'a str>,
) -> Option<u64> {
    struct Node<'a> {
        id: u64,
        name: &'a str,
        is_directory: bool,
    }
    // By the directory that holds it and its name whatever the case. The root is 0.
    let mut nodes: HashMap<(u64, String), Node<'a>> = HashMap::new();
    let mut count = 0;
    let paths = files.map(|path| (path, false));
    for (path, is_directory) in paths.chain(directories.map(|path| (path, true))) {
        if !is_storable(path) {
            return None;
        }
        let mut parent = 0;
        let mut names = path.split('/').peekable();
        while let Some(name) = names.next() {
            let is_directory = is_directory || names.peek().is_some();
            parent = match nodes.entry((parent, name.to_lowercase())) {
                hash_map::Entry::Vacant(place) => {
                    count += 1;
                    if count > ENTRIES_LIMIT {
                        return None;
                    }
                    place.insert(Node {
                        id: count,
                        name,
                        is_directory,
                    });
                    count
                }
                hash_map::Entry::Occupied(node) => {
                    let node = node.get();
                    if node.name != name || !(node.is_directory && is_directory) {
                        return None;
                    }
                    node.id
                }
            };
        }
    }
    Some(count)
}

impl Library {
    /// Where the engines of the player are.
    pub fn engine_dirs(&self) -> PlayerEngineDirs {
        PlayerEngineDirs {
            engines: self.data().join("engines"),
            data: self.data().join("engine-data"),
        }
    }

    pub(crate) fn read_engine(&self, path: PathBuf) -> FoundEngine {
        let engine = EngineFile::open(&path, &self.engine_dirs());
        FoundEngine {
            engine: engine.map(|file| file.engine).map_err(Reason::from),
            path,
        }
    }

    /// Installs the engine found at `path` on a drive, `engine`, in place of an earlier one
    /// of the same id, none of whose games runs. `progress` gets the bytes copied and their
    /// total. Waits for the import that runs.
    pub fn install_engine(
        &self,
        path: &Path,
        engine: &Engine,
        shipped: &Engines,
        interrupt: &Interrupt,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<(), NotInstalled> {
        let _import = lock(&self.import_lock);
        self.unpack_engine(path, engine, shipped, interrupt, &mut progress)
            .map_err(|end| end.or_removal(interrupt))
    }

    fn unpack_engine(
        &self,
        path: &Path,
        engine: &Engine,
        shipped: &Engines,
        interrupt: &Interrupt,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), NotInstalled> {
        let fail = |failure: CopyFailure| failure.at(path);
        let dirs = self.engine_dirs();
        let mut file = EngineFile::open(path, &dirs).map_err(|error| fail(error.into()))?;
        if file.engine != *engine {
            return Err(NotInstalled::Failed(Reason::Damaged));
        }
        if shipped.has_engine(engine.id()) {
            return Err(NotInstalled::Failed(Reason::NotRecognised));
        }
        let total = file.size();
        let space = space(self.data())?;
        self.make_room(file.room(&space))?;
        if space
            .files
            .is_some_and(|files| files < file.entries + FILES_RESERVE)
        {
            return Err(NotInstalled::Failed(Reason::NotEnoughSpace));
        }
        let staging = Staging::create(&self.incoming_dir())?;
        file.unpack(path, staging.path(), interrupt, &mut |copied| {
            progress(copied, total);
        })?;
        tree::set_directory_mode(staging.path())?;
        staging.sync_all()?;
        if interrupt.is_stopped() {
            return Err(NotInstalled::Interrupted(Interruption::Stopped));
        }
        fs::create_dir_all(&dirs.engines)?;
        let place = dirs.engines.join(engine.id());
        if place.exists() {
            staging.exchange(&place)?;
            sync_dir(&dirs.engines)?;
        } else {
            staging.commit(&place, &self.incoming_dir())?;
            sync_dir(self.data())?;
        }
        info!(engine = engine.id(), "player engine installed");
        Ok(())
    }

    /// Removes the engine `id`, none of whose games runs, with its cache, the directory
    /// `cache`. The saves of its games stay. A removal cut short is completed by calling this
    /// again. Waits for the import that runs.
    pub fn remove_engine(&self, id: &str, cache: &Path, data: EngineData) -> io::Result<()> {
        let _import = lock(&self.import_lock);
        let dirs = self.engine_dirs();
        if data == EngineData::Deleted {
            remove_if_there(&dirs.data.join(id))?;
        }
        remove_if_there(cache)?;
        let removed = self.incoming_dir().join("removed-engine");
        remove_if_there(&removed)?;
        match fs::rename(dirs.engines.join(id), &removed) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            Err(_) => return Ok(()),
            Ok(()) => sync_dir(&dirs.engines)?,
        }
        info!(engine = id, ?data, "player engine removed");
        remove_tree(&removed)
    }

    /// Copies `files` of a drive where `engine` wants the files that the player brings it,
    /// under their names there, in place of files of the same names. `progress` gets the
    /// bytes copied and their total. When the console's own storage fails, the files left are
    /// not copied for [`Reason::NotCopied`]; so are all of them if the engine wants none.
    /// Waits for the import that runs.
    pub fn import_engine_files(
        &self,
        engine: &PlayerEngine,
        files: &[PathBuf],
        interrupt: &Interrupt,
        mut progress: impl FnMut(u64, u64),
    ) -> EngineFiles {
        let _import = lock(&self.import_lock);
        let mut report = EngineFiles {
            end: ImportEnd::Completed,
            copied: 0,
            not_copied: Vec::new(),
        };
        let not_copied = |path: &PathBuf, reason| NotImported {
            file: FileName::of(path),
            reason,
        };
        let give_up = |files: &[PathBuf]| -> Vec<_> {
            let left = files.iter();
            left.map(|path| not_copied(path, Reason::NotCopied))
                .collect()
        };
        let directory = engine
            .import_dir()
            .ok_or_else(|| io::ErrorKind::Unsupported.into())
            .and_then(|path| open_directory(self.data(), Path::new(engine.data_dir()), path));
        let directory = match directory {
            Ok(directory) => directory,
            Err(error) => {
                error!(%error, "cannot open where an engine wants its files");
                report.not_copied = give_up(files);
                return report;
            }
        };
        let size_of = |path: &PathBuf| fs::symlink_metadata(path).map_or(0, |found| found.len());
        let sizes: Vec<_> = files.iter().map(size_of).collect();
        let total = sizes.iter().copied().fold(0, u64::saturating_add);
        let mut reads = DriveReads::default();
        let mut done = 0u64;
        for (index, (path, size)) in files.iter().zip(sizes).enumerate() {
            let outcome = self.import_engine_file(&directory, path, interrupt, &mut |copied| {
                reads.succeeded();
                progress(done.saturating_add(copied), total);
            });
            done = done.saturating_add(size);
            if !matches!(outcome, Err(Failure::Skip(Reason::Unreadable))) {
                reads.succeeded();
            } else if let Some(interruption) = reads.failed(interrupt) {
                report.end = ImportEnd::Interrupted(interruption);
                break;
            }
            match outcome {
                Ok(()) => report.copied += 1,
                Err(Failure::Skip(reason)) => {
                    warn!(?reason, "a file was not copied for an engine");
                    report.not_copied.push(not_copied(path, reason));
                }
                Err(Failure::End(end, reason)) => {
                    let failed = reason.map(|reason| not_copied(path, reason));
                    report.not_copied.extend(failed);
                    report.end = end;
                    break;
                }
                Err(Failure::Library(error)) => {
                    error!(%error, "the console's storage failed: no more files are copied");
                    report.not_copied.extend(give_up(&files[index..]));
                    break;
                }
            }
        }
        report
    }

    fn import_engine_file(
        &self,
        directory: &OwnedFd,
        path: &Path,
        interrupt: &Interrupt,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), Failure> {
        let fail = |failure: CopyFailure| failure.at(path);
        let name = path
            .file_name()
            .ok_or(Failure::Skip(Reason::NotRecognised))?;
        let mut source = open_plain_file(path).map_err(fail)?;
        let size = source
            .metadata()
            .map_err(|error| fail(CopyFailure::Read(error)))?
            .len();
        if !is_free_for_a_file(directory, name)? {
            return Err(Failure::Skip(Reason::NotCopied));
        }
        self.make_room(size)?;
        let staging = Staging::create(&self.incoming_dir())?;
        let staged = staging.path().join("file");
        let mut destination = File::create_new(&staged)?;
        copy(&mut source, &mut destination, size, interrupt, progress).map_err(fail)?;
        tree::set_file_mode(&staged, false).map_err(io::Error::other)?;
        destination
            .sync_all()
            .map_err(|error| fail(CopyFailure::Write(error)))?;
        rustix::fs::renameat(CWD, &staged, directory, name).map_err(io::Error::from)?;
        rustix::fs::fsync(directory).map_err(io::Error::from)?;
        Ok(())
    }
}

/// Opens a file that the player picked on a drive. A link there could lead to what the
/// console keeps from engines, so none is followed.
fn open_plain_file(path: &Path) -> Result<File, CopyFailure> {
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let opened = rustix::fs::openat2(CWD, path, flags, Mode::empty(), ResolveFlags::NO_SYMLINKS);
    let file = match opened {
        Ok(file) => File::from(file),
        Err(Errno::LOOP) => return Err(PackageError::NotRecognised.into()),
        Err(error) => return Err(CopyFailure::Read(error.into())),
    };
    if !file.metadata().map_err(CopyFailure::Read)?.is_file() {
        return Err(PackageError::NotRecognised.into());
    }
    Ok(file)
}

/// Whether `directory` has nothing called `name`, or a file that another can replace.
fn is_free_for_a_file(directory: &OwnedFd, name: &OsStr) -> io::Result<bool> {
    match rustix::fs::statat(directory, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(found) => Ok(FileType::from_raw_mode(found.st_mode) == FileType::RegularFile),
        Err(Errno::NOENT) => Ok(true),
        Err(error) => Err(error.into()),
    }
}

/// Opens the directory `path` below `root`, creating and syncing what is missing up to
/// `player_data`. The engine writes in `root`: a link there is not followed, so that nothing
/// is copied elsewhere.
fn open_directory(player_data: &Path, root: &Path, path: &Path) -> io::Result<OwnedFd> {
    let flags = OFlags::DIRECTORY | OFlags::CLOEXEC;
    let resolve = ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS;
    fs::create_dir_all(root)?;
    for parent in root.ancestors().skip(1) {
        sync_dir(parent)?;
        if parent == player_data {
            break;
        }
    }
    let mut directory = rustix::fs::open(root, flags, Mode::empty())?;
    for name in path.components() {
        let name = name.as_os_str();
        match rustix::fs::mkdirat(&directory, name, Mode::from_raw_mode(0o755)) {
            Ok(()) => rustix::fs::fsync(&directory)?,
            Err(Errno::EXIST) => {}
            Err(error) => return Err(error.into()),
        }
        directory = rustix::fs::openat2(&directory, name, flags, Mode::empty(), resolve)?;
    }
    Ok(directory)
}

fn remove_if_there(directory: &Path) -> io::Result<()> {
    match remove_tree(directory) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_one_file_or_one_directory_spelled_one_way() {
        for (files, directories, count) in [
            (
                &["bin/run", "bin/lib/a"][..],
                &["bin", "empty/inner"][..],
                Some(6),
            ),
            (&["a", "a"], &[], None),
            (&["a", "A"], &[], None),
            (&["bin/run", "Bin/lib"], &[], None),
            (&["a/b", "a/B/c"], &[], None),
            (&["a/b"], &["A"], None),
            (&["a"], &["a"], None),
            (&["a"], &["A/b"], None),
            (&["../a"], &[], None),
            (&["a"], &["/b"], None),
        ] {
            let paths = files.iter().copied();
            assert_eq!(
                count_entries(paths, directories.iter().copied()),
                count,
                "{files:?} {directories:?}"
            );
        }
    }

    #[test]
    fn directories_that_paths_imply_count() {
        let deep = |file: u64| format!("{file}/{}f", "d/".repeat(499));
        let paths: Vec<_> = (0..200).map(deep).collect();
        let count = |files: usize| {
            let paths = paths[..files].iter().map(String::as_str);
            count_entries(paths, std::iter::empty())
        };
        assert_eq!(count(100), Some(50_100));
        assert_eq!(count(200), None);
    }
}
