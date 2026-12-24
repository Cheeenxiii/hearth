//! The engines that the player brings
//! ([ADR 0020](../../../docs/adr/0020-offline-first-and-player-engines.md#player-engines)):
//! installing one from a drive, removing it, and copying the files it needs.
//!
//! `hearth-games` reads their manifests and runs them. Nothing here looks at what the files
//! of an engine are.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, File, Permissions};
use std::io::{self, Read as _};
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Component, Path, PathBuf};

use hearth_games::{
    ENGINE_MANIFEST, Engine, Engines, ManifestError, PlayerEngine, PlayerEngineDirs,
    PlayerEngineError, is_storable,
};
use rustix::fs::{AtFlags, CWD, FileType, Mode, OFlags, ResolveFlags};
use rustix::io::Errno;
use tracing::{info, warn};

use crate::format::known_extensions;
use crate::import::{CopyFailure, Failure, Staging, copy};
use crate::interrupt::{Interrupt, REMOVAL_REPORTED_WITHIN};
use crate::library::{Library, lock, remove_tree, sync_dir};
use crate::package::{self, Archive, PackageError};
use crate::programs::NotInstalled;
use crate::scan::{FileName, NotImported, Reason};
use crate::tree;

/// Extension of the files that hold an engine of the player.
pub const ENGINE_EXTENSION: &str = "hearth-engine";

/// Largest total of what such a file holds, in bytes.
const CONTENT_LIMIT: u64 = 4 << 30;

/// Largest manifest read, in bytes.
const MANIFEST_LIMIT: u64 = 64 * 1024;

const PROGRAM_MODE: u32 = 0o755;
const FILE_MODE: u32 = 0o644;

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
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct EngineFiles {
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
}

struct Entry {
    index: usize,
    path: String,
    size: u64,
    mode: u32,
}

impl EngineFile {
    fn open(path: &Path, dirs: &PlayerEngineDirs) -> Result<Self, PackageError> {
        let mut archive = package::open(path)?;
        let mut directories = Vec::new();
        let mut files = Vec::new();
        for index in 0..archive.len() {
            let entry = archive.by_index_raw(index).map_err(package::from_zip)?;
            let name = entry.name().map_err(package::from_zip)?.into_owned();
            let mode = entry.unix_mode().unwrap_or(REGULAR);
            if entry.is_dir() {
                directories.push(name.trim_end_matches('/').to_owned());
                continue;
            }
            package::check_readable(&entry)?;
            if !matches!(mode & TYPE_MASK, 0 | REGULAR) {
                return Err(PackageError::Damaged);
            }
            files.push(Entry {
                index,
                path: name,
                size: entry.size(),
                mode: if mode & 0o111 == 0 {
                    FILE_MODE
                } else {
                    PROGRAM_MODE
                },
            });
        }
        let paths = files.iter().map(|file| file.path.as_str());
        if !make_a_tree(paths, directories.iter().map(String::as_str)) {
            return Err(PackageError::Damaged);
        }
        let total = files.iter().map(|file| file.size);
        if total.fold(0, u64::saturating_add) > CONTENT_LIMIT {
            return Err(PackageError::Damaged);
        }

        let manifest = files
            .iter()
            .find(|file| file.path == ENGINE_MANIFEST && file.size <= MANIFEST_LIMIT)
            .ok_or(PackageError::NotRecognised)?;
        let mut text = String::new();
        archive
            .by_index(manifest.index)
            .map_err(package::from_zip)?
            .take(MANIFEST_LIMIT)
            .read_to_string(&mut text)
            .map_err(package::from_io)?;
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
            file.mode == PROGRAM_MODE
                && program.is_some_and(|program| program == Path::new(&file.path))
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
        })
    }

    fn size(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }

    /// Copies everything into `directory`, not synced.
    fn unpack(
        &mut self,
        directory: &Path,
        interrupt: &Interrupt,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), CopyFailure> {
        let create = |path: &str| {
            tree::create(directory, path)
                .map_err(|refusal| CopyFailure::Write(io::Error::other(refusal)))
        };
        for path in &self.directories {
            create(path)?;
        }
        let mut done = 0;
        for file in &self.files {
            let (parent, name) = tree::split(&file.path);
            let mut destination =
                File::create_new(create(parent)?.join(name)).map_err(CopyFailure::Write)?;
            let mut source = self
                .archive
                .by_index(file.index)
                .map_err(package::from_zip)?;
            let mut progress = |copied| progress(done + copied);
            copy(
                &mut source,
                &mut destination,
                file.size,
                interrupt,
                &mut progress,
            )?;
            destination
                .set_permissions(Permissions::from_mode(file.mode))
                .map_err(CopyFailure::Write)?;
            done += file.size;
        }
        Ok(())
    }
}

/// Whether these paths can be kept together: each names one file or one directory, and is
/// spelled one way wherever it is.
fn make_a_tree<'a>(
    mut files: impl Iterator<Item = &'a str>,
    mut directories: impl Iterator<Item = &'a str>,
) -> bool {
    let mut directory_spellings = HashMap::new();
    let mut add_directory = |path: &'a str| {
        let ends = path.match_indices('/').map(|(end, _)| end);
        ends.chain([path.len()]).all(|end| {
            let part = &path[..end];
            *directory_spellings
                .entry(part.to_lowercase())
                .or_insert(part)
                == part
        })
    };
    let mut file_names = HashSet::new();
    let add_file = |path: &'a str| {
        let (parent, _) = tree::split(path);
        is_storable(path)
            && file_names.insert(path.to_lowercase())
            && (parent.is_empty() || add_directory(parent))
    };
    files.all(add_file)
        && directories.all(|path| is_storable(path) && add_directory(path))
        && !file_names
            .iter()
            .any(|path| directory_spellings.contains_key(path))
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
        self.make_room(total)?;
        let staging = Staging::create(&self.incoming_dir())?;
        file.unpack(staging.path(), interrupt, &mut |copied| {
            progress(copied, total);
        })
        .map_err(fail)?;
        fs::set_permissions(staging.path(), Permissions::from_mode(PROGRAM_MODE))?;
        staging.sync_all()?;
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
    /// again.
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
    /// bytes copied and their total. Waits for the import that runs.
    pub fn import_engine_files(
        &self,
        engine: &PlayerEngine,
        files: &[PathBuf],
        interrupt: &Interrupt,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<EngineFiles, NotInstalled> {
        let _import = lock(&self.import_lock);
        let Some(import_dir) = engine.import_dir() else {
            return Err(NotInstalled::Failed(Reason::NotCopied));
        };
        let directory = open_directory(Path::new(engine.data_dir()), import_dir)?;
        let size_of = |path: &PathBuf| fs::metadata(path).map_or(0, |found| found.len());
        let sizes: Vec<_> = files.iter().map(size_of).collect();
        let total = sizes.iter().copied().fold(0, u64::saturating_add);
        let mut report = EngineFiles::default();
        let mut done = 0;
        for (path, size) in files.iter().zip(sizes) {
            let mut progress = |copied| progress(done + copied, total);
            match self.import_engine_file(&directory, path, size, interrupt, &mut progress) {
                Ok(()) => report.copied += 1,
                Err(Failure::Skip(reason)) => {
                    if reason == Reason::Unreadable
                        && report
                            .not_copied
                            .last()
                            .is_none_or(|last| last.reason != reason)
                        && let Some(interruption) = interrupt.wait(REMOVAL_REPORTED_WITHIN)
                    {
                        return Err(NotInstalled::Interrupted(interruption));
                    }
                    warn!(?reason, "a file was not copied for an engine");
                    report.not_copied.push(NotImported {
                        file: FileName::of(path),
                        reason,
                    });
                }
                Err(failure) => return Err(failure.into()),
            }
            done += size;
        }
        Ok(report)
    }

    fn import_engine_file(
        &self,
        directory: &OwnedFd,
        path: &Path,
        size: u64,
        interrupt: &Interrupt,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), Failure> {
        let fail = |failure: CopyFailure| failure.at(path);
        let name = path
            .file_name()
            .filter(|_| path.is_file())
            .ok_or_else(|| fail(PackageError::Unreadable.into()))?;
        if !is_free_for_a_file(directory, name)? {
            return Err(Failure::Skip(Reason::NotCopied));
        }
        self.make_room(size)?;
        let staging = Staging::create(&self.incoming_dir())?;
        let staged = staging.path().join("file");
        let mut source = File::open(path).map_err(|error| fail(CopyFailure::Read(error)))?;
        let mut destination = File::create_new(&staged)?;
        copy(&mut source, &mut destination, size, interrupt, progress).map_err(fail)?;
        destination.set_permissions(Permissions::from_mode(FILE_MODE))?;
        destination
            .sync_all()
            .map_err(|error| fail(CopyFailure::Write(error)))?;
        rustix::fs::renameat(CWD, &staged, directory, name).map_err(io::Error::from)?;
        rustix::fs::fsync(directory).map_err(io::Error::from)?;
        Ok(())
    }
}

/// Whether `directory` has nothing called `name`, or a file that another can replace.
fn is_free_for_a_file(directory: &OwnedFd, name: &OsStr) -> io::Result<bool> {
    match rustix::fs::statat(directory, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(found) => Ok(FileType::from_raw_mode(found.st_mode) == FileType::RegularFile),
        Err(Errno::NOENT) => Ok(true),
        Err(error) => Err(error.into()),
    }
}

/// Opens the directory `path` below `root`, creating what is missing. The engine writes in
/// `root`: a link there is not followed, so that nothing is copied elsewhere.
fn open_directory(root: &Path, path: &Path) -> Result<OwnedFd, NotInstalled> {
    let flags = OFlags::DIRECTORY | OFlags::CLOEXEC;
    fs::create_dir_all(root)?;
    let mut directory = rustix::fs::open(root, flags, Mode::empty()).map_err(io::Error::from)?;
    for component in path.components() {
        let Component::Normal(name) = component else {
            return Err(NotInstalled::Failed(Reason::NotCopied));
        };
        match rustix::fs::mkdirat(&directory, name, Mode::from_raw_mode(PROGRAM_MODE)) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(error) => return Err(io::Error::from(error).into()),
        }
        let resolve = ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS;
        directory = match rustix::fs::openat2(&directory, name, flags, Mode::empty(), resolve) {
            Ok(inner) => inner,
            Err(Errno::LOOP | Errno::NOTDIR) => {
                warn!(directory = %path.display(), "an engine put something else in place of its directory");
                return Err(NotInstalled::Failed(Reason::NotCopied));
            }
            Err(error) => return Err(io::Error::from(error).into()),
        };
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
        for (files, directories, fit) in [
            (
                &["bin/run", "bin/lib/a"][..],
                &["bin", "empty/inner"][..],
                true,
            ),
            (&["a", "a"], &[], false),
            (&["a", "A"], &[], false),
            (&["bin/run", "Bin/lib"], &[], false),
            (&["a/b", "a/B/c"], &[], false),
            (&["a/b"], &["A"], false),
            (&["a"], &["a"], false),
            (&["a"], &["A/b"], false),
            (&["../a"], &[], false),
            (&["a"], &["/b"], false),
        ] {
            let paths = files.iter().copied();
            assert_eq!(
                make_a_tree(paths, directories.iter().copied()),
                fit,
                "{files:?} {directories:?}"
            );
        }
    }
}
