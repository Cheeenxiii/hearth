//! The files of a game: where each is on a drive, and which ones a game of several needs
//! ([ADR 0031](../../../docs/adr/0031-games-of-several-files.md)).

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::discs;
use crate::format::{GameFormat, Layout};
use crate::package::{self, Archive, PackageError};

/// Longest path of a file below `content/`, in bytes, which leaves the system room for the
/// directories above it.
const PATH_LIMIT: usize = 1024;

/// Where a file is.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum At {
    /// On the drive.
    File(PathBuf),
    /// An entry of the archive its candidate comes from.
    Entry(usize),
    /// Nowhere yet: the import writes it, with this text.
    Written(String),
}

impl At {
    /// The first `limit` bytes of the file. An entry is read from `archive`, the archive at
    /// `source` when the caller has it open, or else from the archive opened here.
    pub(crate) fn read(
        &self,
        source: &Path,
        archive: Option<&mut Archive>,
        limit: u64,
    ) -> Result<Vec<u8>, PackageError> {
        match self {
            Self::File(path) => read_limited(File::open(path).map_err(package::from_io)?, limit),
            Self::Entry(index) => {
                let mut opened = None;
                let archive = match archive {
                    Some(archive) => archive,
                    None => opened.insert(package::open(source)?),
                };
                read_limited(archive.by_index(*index).map_err(package::from_zip)?, limit)
            }
            Self::Written(text) => read_limited(text.as_bytes(), limit),
        }
    }
}

fn read_limited(reader: impl Read, limit: u64) -> Result<Vec<u8>, PackageError> {
    let mut bytes = Vec::new();
    reader
        .take(limit)
        .read_to_end(&mut bytes)
        .map_err(package::from_io)?;
    Ok(bytes)
}

/// A file of a game of several.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct GameFile {
    /// Its path below the game's `content/` on the console, as the game spells it.
    pub path: String,
    pub found: Found,
    /// Part of the game's data, which its id is made of, rather than a description of it.
    pub data: bool,
}

/// A file found in a folder.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Found {
    pub at: At,
    pub size: u64,
    /// What another file of the same name and size likely has otherwise: the time the drive
    /// gives for its last change, in nanoseconds, or the CRC-32 of an entry.
    pub version: u128,
}

/// The folder a game was found in, on a drive or in an archive.
pub(crate) trait Folder {
    /// The file at `path`, relative to the folder, whatever the case of its name there.
    fn find(&mut self, path: &str) -> Result<Option<Found>, PackageError>;

    /// The first `limit` bytes of a file found in the folder.
    fn read(&mut self, file: &Found, limit: u64) -> Result<Vec<u8>, PackageError>;
}

/// The files of the game whose entry file, of format `format`, is `name` in `folder`: the
/// entry first, none for a game of one file.
pub(crate) fn of_game(
    format: GameFormat,
    name: &str,
    folder: &mut dyn Folder,
) -> Result<Vec<GameFile>, PackageError> {
    let files = match format.layout {
        Layout::OneFile => return Ok(Vec::new()),
        Layout::Cue => discs::of_disc(name, folder)?,
        Layout::Image => {
            let files = discs::of_disc(name, folder)?;
            if files.len() == 1 {
                return Ok(Vec::new());
            }
            files
        }
        Layout::Discs => discs::of_list(name, folder)?,
    };
    check_paths(&files)?;
    Ok(files)
}

/// Refuses files whose paths the console cannot tell apart, or keep together.
pub(crate) fn check_paths(files: &[GameFile]) -> Result<(), PackageError> {
    // Paths that differ by case alone would be one file to some games.
    let mut paths = HashSet::new();
    let distinct = files
        .iter()
        .all(|file| paths.insert(file.path.to_lowercase()));
    let in_a_file = |path: &String| {
        path.match_indices('/')
            .any(|(end, _)| paths.contains(&path[..end]))
    };
    if !distinct || paths.iter().any(in_a_file) {
        return Err(PackageError::NotRecognised);
    }
    Ok(())
}

/// The file that a game names `path`. A game that lacks one is damaged; one with a path the
/// console cannot keep is not recognised.
pub(crate) fn locate(folder: &mut dyn Folder, path: &str) -> Result<Found, PackageError> {
    if !is_storable(path) {
        return Err(PackageError::NotRecognised);
    }
    folder.find(path)?.ok_or(PackageError::Damaged)
}

/// Whether a path a game gives can be kept as it is below `content/`: relative, of plain
/// names, with the separator of the console, and not too long. A replacement character
/// stands for bytes that were not UTF-8.
fn is_storable(path: &str) -> bool {
    path.len() <= PATH_LIMIT
        && !path
            .contains(|c: char| matches!(c, '\\' | char::REPLACEMENT_CHARACTER) || c.is_control())
        && path
            .split('/')
            .all(|name| !matches!(name, "" | "." | "..") && name.len() <= 255)
}

/// Names of files, found whatever their case. Among names that differ only by case, the
/// one spelled as asked is preferred, then the first in order.
#[derive(Debug)]
pub(crate) struct Names<T>(HashMap<String, Vec<(String, T)>>);

impl<T> Names<T> {
    pub(crate) fn new(names: impl IntoIterator<Item = (String, T)>) -> Self {
        let mut by_key: HashMap<String, Vec<_>> = HashMap::new();
        for (name, file) in names {
            by_key
                .entry(name.to_lowercase())
                .or_default()
                .push((name, file));
        }
        Self(by_key)
    }

    pub(crate) fn get(&self, name: &str) -> Option<&T> {
        self.0
            .get(&name.to_lowercase())?
            .iter()
            .min_by_key(|(found, _)| (found != name, found))
            .map(|(_, file)| file)
    }
}

/// A folder of a mounted drive. Each of its folders is listed once, when a game first asks
/// for a file of it.
pub(crate) struct DriveFolder {
    dir: PathBuf,
    listed: HashMap<PathBuf, Names<PathBuf>>,
}

impl DriveFolder {
    pub(crate) fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            listed: HashMap::new(),
        }
    }

    /// The path of `name` in `dir`.
    fn child(&mut self, dir: &Path, name: &str) -> Result<Option<PathBuf>, PackageError> {
        if !self.listed.contains_key(dir) {
            let mut names = Vec::new();
            for entry in fs::read_dir(dir).map_err(package::from_io)? {
                let entry = entry.map_err(package::from_io)?;
                if let Ok(name) = entry.file_name().into_string() {
                    names.push((name, entry.path()));
                }
            }
            self.listed.insert(dir.to_owned(), Names::new(names));
        }
        Ok(self
            .listed
            .get(dir)
            .and_then(|names| names.get(name))
            .cloned())
    }
}

impl Folder for DriveFolder {
    fn find(&mut self, path: &str) -> Result<Option<Found>, PackageError> {
        let mut at = self.dir.clone();
        let mut names = path.split('/').peekable();
        while let Some(name) = names.next() {
            let Some(child) = self.child(&at, name)? else {
                return Ok(None);
            };
            // A link is not followed: it could leave the drive.
            let metadata = fs::symlink_metadata(&child).map_err(package::from_io)?;
            if names.peek().is_none() {
                return Ok(metadata.is_file().then(|| Found {
                    size: metadata.len(),
                    version: metadata
                        .modified()
                        .ok()
                        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
                        .map_or(0, |since| since.as_nanos()),
                    at: At::File(child),
                }));
            }
            if !metadata.is_dir() {
                return Ok(None);
            }
            at = child;
        }
        Ok(None)
    }

    fn read(&mut self, file: &Found, limit: u64) -> Result<Vec<u8>, PackageError> {
        file.at.read(&self.dir, None, limit)
    }
}

/// A folder of a ZIP archive.
pub(crate) struct ArchiveFolder<'a> {
    pub source: &'a Path,
    pub archive: &'a mut Archive,
    /// Every entry of the archive, by its name with `/` as separator.
    pub names: &'a Names<usize>,
    /// The start of the names in the folder: empty, or ending with `/`.
    pub folder: &'a str,
}

impl Folder for ArchiveFolder<'_> {
    fn find(&mut self, path: &str) -> Result<Option<Found>, PackageError> {
        let Some(&index) = self.names.get(&format!("{}{path}", self.folder)) else {
            return Ok(None);
        };
        package::found(self.archive, index).map(Some)
    }

    fn read(&mut self, file: &Found, limit: u64) -> Result<Vec<u8>, PackageError> {
        file.at.read(self.source, Some(self.archive), limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_relative_paths_are_kept() {
        for path in ["game.bin", "CD 1/Track 01.bin", "..game", "é.bin"] {
            assert!(is_storable(path), "{path}");
        }
        let long = "x".repeat(256);
        for path in [
            "",
            "a\u{fffd}b",
            "/game.bin",
            "a//b",
            "./a",
            "../a",
            "a/..",
            "a/",
            "a\\b",
            "a\nb",
            &long,
        ] {
            assert!(!is_storable(path), "{path}");
        }
    }

    #[test]
    fn a_name_is_found_in_any_case_and_as_spelled_first() {
        let names =
            Names::new([("B.bin", 1), ("b.bin", 2), ("C.BIN", 3)].map(|(n, i)| (n.into(), i)));
        assert_eq!(names.get("b.bin"), Some(&2));
        assert_eq!(names.get("B.BIN"), Some(&1));
        assert_eq!(names.get("c.bin"), Some(&3));
        assert_eq!(names.get("d.bin"), None);
    }
}
