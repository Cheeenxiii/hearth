//! Finding the games on a mounted drive.
//!
//! The scan walks the whole drive without hashing anything, so that the list of games is
//! known within seconds of the drive being mounted. Titles of raw files are cleaned file
//! names; a package gives its own. A candidate whose file name and size match the source
//! of a game installed earlier is marked as already on the console (a heuristic: the copy
//! decides by game id). Covers are found by name, as [`crate::cover`] describes, and read
//! only when shown.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use hearth_games::SystemId;
use tracing::{debug, warn};

use crate::cover::{Cover, CoverAt, Images};
use crate::format::{self, GameFormat, PACKAGE_EXTENSION, ZIP_EXTENSION};
use crate::interrupt::{Interrupt, REMOVAL_REPORTED_WITHIN};
use crate::library::{Library, Result};
use crate::package::{self, Entry, Package, PackageError};
use crate::title;

/// Deepest folder level searched, the drive's root being level 0.
const MAX_DEPTH: usize = 16;

/// A game found on a drive.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Candidate {
    title: String,
    size: u64,
    already_on_console: bool,
    pub(crate) source: Source,
    pub(crate) cover: Option<Cover>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Source {
    File {
        path: PathBuf,
        format: GameFormat,
    },
    ZipEntry {
        path: PathBuf,
        entry: Entry,
    },
    Package {
        path: PathBuf,
        /// Size of the package file.
        file_size: u64,
        package: Package,
    },
}

/// The name of a file on the drive, as shown when it could not be imported.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FileName {
    /// The file's name, without its folder.
    pub file: String,
    /// For a game inside a ZIP archive, the game's name in the archive, without its folder.
    pub entry: Option<String>,
}

impl FileName {
    fn of(path: &Path) -> Self {
        Self {
            file: path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            entry: None,
        }
    }
}

impl Candidate {
    /// The title shown before the game is imported.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Size of the game on the console, in bytes, as the drive declares it.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// A game of the same file name and size is installed.
    pub fn already_on_console(&self) -> bool {
        self.already_on_console
    }

    /// Whether the drive holds a cover for the game, readable or not.
    pub fn has_cover(&self) -> bool {
        self.cover.is_some()
    }

    /// The game's cover, PNG or JPEG: the cover of its package, or the image beside it
    /// with the same name. `None` when there is none or it cannot be shown. Reads the
    /// drive: call it off the UI thread.
    pub fn read_cover(&self) -> Option<Vec<u8>> {
        let cover = self.cover.as_ref()?;
        cover
            .read(self.path(), None)
            .inspect_err(
                |error| debug!(path = %self.path().display(), %error, "cannot read a cover"),
            )
            .ok()
    }

    pub fn file_name(&self) -> FileName {
        match &self.source {
            Source::File { path, .. } | Source::Package { path, .. } => FileName::of(path),
            Source::ZipEntry { path, entry } => FileName {
                entry: Some(format::base_name(&entry.name).to_owned()),
                ..FileName::of(path)
            },
        }
    }

    pub(crate) fn format(&self) -> GameFormat {
        match &self.source {
            Source::File { format, .. } => *format,
            Source::ZipEntry { entry, .. } => entry.format,
            Source::Package { package, .. } => package.game.format,
        }
    }

    pub(crate) fn path(&self) -> &Path {
        match &self.source {
            Source::File { path, .. }
            | Source::ZipEntry { path, .. }
            | Source::Package { path, .. } => path,
        }
    }

    /// The name and size that identify the source for the duplicate heuristic.
    pub(crate) fn source_key(&self) -> (String, u64) {
        match &self.source {
            Source::File { .. } => (self.file_name().file, self.size),
            Source::ZipEntry { entry, .. } => {
                (format::base_name(&entry.name).to_owned(), entry.size)
            }
            Source::Package { file_size, .. } => (self.file_name().file, *file_size),
        }
    }
}

/// Why a file was not imported; each has its own text on the import summary.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reason {
    /// "Damaged file": a package fails its checks, or a file is truncated.
    Damaged,
    /// "Needs a newer Hearth".
    NeedsNewerHearth,
    /// "Not a recognised game".
    NotRecognised,
    /// "Couldn't be read".
    Unreadable,
    /// "Not enough space".
    NotEnoughSpace,
    /// "Couldn't be copied": the console's own storage failed.
    NotCopied,
}

impl From<PackageError> for Reason {
    fn from(error: PackageError) -> Self {
        match error {
            PackageError::Damaged => Self::Damaged,
            PackageError::NeedsNewerHearth => Self::NeedsNewerHearth,
            PackageError::NotRecognised => Self::NotRecognised,
            PackageError::Unreadable => Self::Unreadable,
        }
    }
}

/// A file that will not be imported, and why.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NotImported {
    pub file: FileName,
    pub reason: Reason,
}

/// What a drive holds.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct DriveContents {
    /// New games by title, then games already on the console by title. Files of the same
    /// name and size are listed once.
    pub games: Vec<Candidate>,
    /// Packages and game files that cannot be imported.
    pub refused: Vec<NotImported>,
}

impl DriveContents {
    /// The games not yet on the console.
    pub fn new_games(&self) -> impl Iterator<Item = &Candidate> {
        self.games.iter().filter(|game| !game.already_on_console)
    }
}

impl Library {
    /// Lists the games on the drive whose file systems are mounted at `mounts` that
    /// `systems` run, calling `checked` with the number of game files, packages and ZIP
    /// archives examined so far. `None` when `interrupt` was set. Fails only when none of
    /// the mounts can be read; unreadable folders below them are logged and skipped.
    /// Blocks on the drive: call it off the UI thread.
    pub fn scan(
        &self,
        mounts: &[PathBuf],
        systems: &[SystemId],
        interrupt: &Interrupt,
        mut checked: impl FnMut(u64),
    ) -> Result<Option<DriveContents>> {
        let mut contents = DriveContents::default();
        let mut files = 0;
        let mut pending: Vec<_> = mounts.iter().map(|mount| (mount.clone(), 0)).collect();
        let mut unread_mounts = 0;
        let mut unread = false;
        while let Some((dir, depth)) = pending.pop() {
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(error) => {
                    warn!(dir = %dir.display(), %error, "cannot read a folder of the drive");
                    unread = true;
                    if depth == 0 {
                        unread_mounts += 1;
                        if unread_mounts == mounts.len() {
                            return match interrupt.wait(REMOVAL_REPORTED_WITHIN) {
                                Some(_) => Ok(None),
                                None => Err(error.into()),
                            };
                        }
                    }
                    continue;
                }
            };
            // The whole folder is listed first, so that a game file finds the image
            // beside it wherever the folder lists it.
            let mut images = Images::default();
            let mut found = Vec::new();
            for entry in entries {
                if interrupt.get().is_some() {
                    return Ok(None);
                }
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(error) => {
                        warn!(dir = %dir.display(), %error, "cannot read a folder entry");
                        unread = true;
                        continue;
                    }
                };
                let name = entry.file_name().to_string_lossy().into_owned();
                if format::is_system_entry(&name) {
                    continue;
                }
                let kind = match entry.file_type() {
                    Ok(kind) => kind,
                    Err(error) => {
                        warn!(path = %entry.path().display(), %error, "cannot read a file's type");
                        unread = true;
                        continue;
                    }
                };
                if kind.is_dir() && depth < MAX_DEPTH {
                    pending.push((entry.path(), depth + 1));
                } else if kind.is_file() {
                    images.add(&name, entry.path());
                    if may_hold_games(&name) {
                        found.push(entry.path());
                    }
                }
            }
            for path in found {
                if interrupt.get().is_some() {
                    return Ok(None);
                }
                files += 1;
                unread |= !examine(&path, systems, &images, &mut contents);
                checked(files);
            }
        }

        // What could not be read may be the start of a removal.
        if unread && interrupt.wait(REMOVAL_REPORTED_WITHIN).is_some() {
            return Ok(None);
        }

        // Of files with the same name and size, listed once, one with an image beside it
        // is kept.
        contents.games.sort_by_key(|game| game.cover.is_none());
        let mut seen = HashSet::new();
        contents.games.retain(|game| seen.insert(game.source_key()));
        for game in &mut contents.games {
            let (name, size) = game.source_key();
            game.already_on_console = self.has_source(&name, size)?;
        }
        contents
            .games
            .sort_by_cached_key(|game| (game.already_on_console, game.title.to_lowercase()));
        Ok(Some(contents))
    }
}

/// Whether a file of this name is a game file, a package or a ZIP archive.
fn may_hold_games(name: &str) -> bool {
    format::game_format(name).is_some()
        || matches!(
            format::extension_of(name).as_deref(),
            Some(PACKAGE_EXTENSION | ZIP_EXTENSION)
        )
}

/// Adds what the file at `path` holds to `contents`; false when the drive failed a read.
/// `images` are those of its folder.
fn examine(
    path: &Path,
    systems: &[SystemId],
    images: &Images<PathBuf>,
    contents: &mut DriveContents,
) -> bool {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let beside = images.beside(&name).map(|(path, art)| Cover {
        at: CoverAt::File(path.clone()),
        art,
        declared: false,
    });
    let refuse = |contents: &mut DriveContents, reason: Reason| {
        contents.refused.push(NotImported {
            file: FileName::of(path),
            reason,
        });
        reason != Reason::Unreadable
    };

    if let Some(format) = format::game_format(&name) {
        if !systems.contains(&format.system) {
            return true;
        }
        let Ok(metadata) = fs::metadata(path) else {
            return refuse(contents, Reason::Unreadable);
        };
        contents.games.push(Candidate {
            title: title::clean(format::stem(&name)),
            size: metadata.len(),
            already_on_console: false,
            source: Source::File {
                path: path.to_owned(),
                format,
            },
            cover: beside,
        });
        return true;
    }

    let extension = format::extension_of(&name);
    let is_package_file = extension.as_deref() == Some(PACKAGE_EXTENSION);
    if !is_package_file && extension.as_deref() != Some(ZIP_EXTENSION) {
        return true;
    }
    let unreadable_archive = |error: PackageError| {
        warn!(path = %path.display(), %error, "cannot read a ZIP archive");
        error != PackageError::Unreadable
    };
    let mut archive = match package::open(path) {
        Ok(archive) => archive,
        Err(error) if is_package_file => return refuse(contents, error.into()),
        Err(error) => return unreadable_archive(error),
    };
    // A package renamed to `.zip` is still a package.
    if is_package_file || package::is_package(&archive) {
        let file_size = fs::metadata(path).map_or(0, |metadata| metadata.len());
        let package = match package::read_package(&mut archive, systems) {
            Ok(package) => package,
            Err(error) => return refuse(contents, error.into()),
        };
        contents.games.push(Candidate {
            title: package.title.clone(),
            size: package.game.size,
            already_on_console: false,
            cover: package.cover.clone().or(beside),
            source: Source::Package {
                path: path.to_owned(),
                file_size,
                package,
            },
        });
        return true;
    }
    // The image beside an archive is the cover of the one game it holds.
    let games = match package::games(&mut archive, systems) {
        Ok(games) => games,
        Err(error) => return unreadable_archive(error),
    };
    let alone = games.len() == 1;
    for (entry, cover) in games {
        contents.games.push(Candidate {
            title: title::clean(format::stem(&entry.name)),
            size: entry.size,
            already_on_console: false,
            cover: cover.or_else(|| beside.clone().filter(|_| alone)),
            source: Source::ZipEntry {
                path: path.to_owned(),
                entry,
            },
        });
    }
    true
}
