//! Finding the games on a mounted drive.
//!
//! The scan walks the whole drive without hashing anything, so that the list of games is
//! known within seconds of the drive being mounted. Titles of raw files are cleaned file
//! names; a package gives its own. The folder of a Windows game is one game, unless there
//! are games for a console in it ([`crate::windows`]). A candidate whose file name and size match the source
//! of a game installed earlier is marked as already on the console (a heuristic: the copy
//! decides by game id). A game its console's keys still protect is refused from its
//! headers, before the player chooses it. Covers are found by name, as [`crate::cover`]
//! describes, and read only when shown.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use hearth_games::SystemId;
use tracing::{debug, warn};

use crate::chd::DiscReader;
use crate::cover::{ArtFormat, Cover, Images};
use crate::disc::Image;
use crate::files::{self, ArchiveFolder, At, DriveFolder, Found, GameFile, Names};
use crate::format::{self, GameFormat, PACKAGE_EXTENSION, System, ZIP_EXTENSION};
use crate::interrupt::{Interrupt, REMOVAL_REPORTED_WITHIN};
use crate::library::{Library, Result};
use crate::package::{self, Archive, Entry, Package, PackageError};
use crate::title;
use crate::windows;

/// Deepest folder level searched, the drive's root being level 0.
const MAX_DEPTH: usize = 16;

/// Most files listed for the games of several files of one archive, whose sheets may each
/// name the same ones.
const ARCHIVE_FILES_LIMIT: usize = 10_000;

/// Most games of one archive that are read to know more than their extension says. Each
/// may have to be unpacked as far as 16 MB.
const ARCHIVE_READ_LIMIT: usize = 1_000;

/// A game found on a drive.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Candidate {
    title: String,
    size: u64,
    already_on_console: bool,
    pub(crate) format: GameFormat,
    pub(crate) source: Source,
    /// The files of a game of several, the one the engine opens first; empty for a game of
    /// one file.
    pub(crate) files: Vec<GameFile>,
    pub(crate) cover: Option<Cover>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Source {
    File {
        path: PathBuf,
    },
    /// The folder of a Windows game.
    Folder {
        path: PathBuf,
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

    fn of_entry(path: &Path, entry: &Entry) -> Self {
        Self {
            entry: Some(format::base_name(&entry.name).to_owned()),
            ..Self::of(path)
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
            Source::File { path } | Source::Folder { path } | Source::Package { path, .. } => {
                FileName::of(path)
            }
            Source::ZipEntry { path, entry } => FileName::of_entry(path, entry),
        }
    }

    pub(crate) fn path(&self) -> &Path {
        match &self.source {
            Source::File { path }
            | Source::Folder { path }
            | Source::ZipEntry { path, .. }
            | Source::Package { path, .. } => path,
        }
    }

    /// The archive the game is in, if it is in one.
    pub(crate) fn open_archive(&self) -> Result<Option<Archive>, PackageError> {
        match &self.source {
            Source::File { .. } | Source::Folder { .. } => Ok(None),
            Source::ZipEntry { path, .. } | Source::Package { path, .. } => {
                package::open(path).map(Some)
            }
        }
    }

    /// The name and size that identify the source for the duplicate heuristic.
    pub(crate) fn source_key(&self) -> (String, u64) {
        match &self.source {
            Source::File { .. } | Source::Folder { .. } => (self.file_name().file, self.size),
            Source::ZipEntry { entry, .. } => {
                (format::base_name(&entry.name).to_owned(), self.size)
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
    /// "Encrypted game": the keys of its console still protect it.
    Encrypted,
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
            PackageError::Encrypted => Self::Encrypted,
            PackageError::Unreadable => Self::Unreadable,
        }
    }
}

/// A file, or the folder of a Windows game, that will not be imported, and why.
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
    /// Packages, game files and folders of Windows games that cannot be imported.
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
        let mut examined: Vec<(PathBuf, DriveContents)> = Vec::new();
        let mut windows_games = Vec::new();
        let mut files = 0;
        let mut pending: Vec<_> = mounts
            .iter()
            .map(|mount| (mount.clone(), 0, None))
            .collect();
        let mut unread_mounts = 0;
        let mut unread = false;
        let disc_reader = DiscReader {
            program: &self.disc_reader,
            interrupt,
        };
        while let Some((dir, depth, cover)) = pending.pop() {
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
            // The drive itself is no game's folder, whatever programs are on it.
            if depth > 0 && systems.contains(&SystemId::Pc) {
                let program = windows::program_in(&dir).map_err(package::from_io);
                if let Some(program) = program.transpose() {
                    windows_games.push(WindowsGame {
                        dir: dir.clone(),
                        program,
                        cover,
                    });
                }
            }
            // The whole folder is listed first, so that a game file finds the image
            // beside it wherever the folder lists it.
            let mut folder = DriveFolder::new(dir.clone(), disc_reader);
            let mut images = Images::default();
            let mut found = Vec::new();
            let mut folders = Vec::new();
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
                    folders.push((name, entry.path()));
                } else if kind.is_file() {
                    images.add(&name, entry.path());
                    if may_hold_games(&name) {
                        found.push(entry.path());
                    }
                }
            }
            for (name, path) in folders {
                pending.push((path, depth + 1, cover_beside(images.beside_folder(&name))));
            }
            for path in found {
                if interrupt.get().is_some() {
                    return Ok(None);
                }
                files += 1;
                let mut contents = DriveContents::default();
                unread |= !examine(
                    &path,
                    systems,
                    &mut folder,
                    &images,
                    interrupt,
                    &mut contents,
                );
                examined.push((path, contents));
                checked(files);
            }
        }

        for game in windows_games {
            if interrupt.get().is_some() {
                return Ok(None);
            }
            unread |= !game.examine(&mut examined, interrupt);
        }

        // The last file may have ended early.
        if interrupt.get().is_some() {
            return Ok(None);
        }
        // What could not be read may be the start of a removal.
        if unread && interrupt.wait(REMOVAL_REPORTED_WITHIN).is_some() {
            return Ok(None);
        }

        let mut contents = DriveContents::default();
        for (_, mut part) in examined {
            contents.games.append(&mut part.games);
            contents.refused.append(&mut part.refused);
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
    format::file_type(name).is_some()
        || matches!(
            format::extension_of(name).as_deref(),
            Some(PACKAGE_EXTENSION | ZIP_EXTENSION)
        )
}

/// The cover in an image found beside a game.
fn cover_beside(image: Option<(&PathBuf, ArtFormat)>) -> Option<Cover> {
    image.map(|(path, art)| Cover {
        at: At::File(path.clone()),
        art,
        declared: false,
    })
}

/// A folder with a Windows program that may start a game.
struct WindowsGame {
    dir: PathBuf,
    /// Path of the program below the folder, or why it is not known.
    program: Result<String, PackageError>,
    cover: Option<Cover>,
}

impl WindowsGame {
    /// Makes the folder one game in `examined`, what the drive holds by path, in place of
    /// what was found in it. Changes nothing if the folder is in such a game, or holds
    /// packages or games for a console. False when the drive failed a read.
    fn examine(self, examined: &mut Vec<(PathBuf, DriveContents)>, interrupt: &Interrupt) -> bool {
        let is_no_game = examined.iter().any(|(path, contents)| {
            let is_console_game =
                |game: &Candidate| windows::is_console_game(game.format.extension, game.size);
            let is_package = path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case(PACKAGE_EXTENSION));
            self.dir.starts_with(path)
                || (path.starts_with(&self.dir)
                    && (is_package || contents.games.iter().any(is_console_game)))
        });
        if is_no_game {
            return true;
        }
        let mut contents = DriveContents::default();
        let mut read = true;
        let files = self
            .program
            .and_then(|program| windows::files_of(&self.dir, &program, interrupt));
        match files {
            Ok(Some(files)) => contents.games.push(Candidate {
                title: title::clean(&FileName::of(&self.dir).file),
                size: size_of(0, &files),
                already_on_console: false,
                format: windows::FORMAT,
                source: Source::Folder {
                    path: self.dir.clone(),
                },
                files,
                cover: self.cover,
            }),
            Ok(None) => return true,
            Err(error) => {
                warn!(dir = %self.dir.display(), ?error, "cannot take the folder of a game");
                read = error != PackageError::Unreadable;
                contents.refused.push(NotImported {
                    file: FileName::of(&self.dir),
                    reason: error.into(),
                });
            }
        }
        examined.retain(|(path, _)| !path.starts_with(&self.dir));
        examined.push((self.dir, contents));
        read
    }
}

/// Adds what the file at `path` holds to `contents`; false when the drive failed a read.
/// `images` are those of its `folder`. Ends early once `interrupt` is set.
fn examine(
    path: &Path,
    systems: &[SystemId],
    folder: &mut DriveFolder<'_>,
    images: &Images<PathBuf>,
    interrupt: &Interrupt,
    contents: &mut DriveContents,
) -> bool {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let beside = cover_beside(images.beside(&name));
    let refuse = |contents: &mut DriveContents, reason: Reason| {
        contents.refused.push(NotImported {
            file: FileName::of(path),
            reason,
        });
        reason != Reason::Unreadable
    };

    if let Some(kind) = format::file_type(&name) {
        if !kind.may_be_for(systems) {
            return true;
        }
        let Ok(metadata) = fs::metadata(path) else {
            return refuse(contents, Reason::Unreadable);
        };
        let found = Found::on_drive(path.to_owned(), &metadata);
        let (format, files) = match files::of_game(kind, &name, &found, folder) {
            Ok(game) => game,
            Err(error) => return refuse(contents, error.into()),
        };
        if !systems.contains(&format.system) {
            return true;
        }
        contents.games.push(Candidate {
            title: title::clean(format::stem(&name)),
            size: size_of(metadata.len(), &files),
            already_on_console: false,
            files,
            format,
            source: Source::File {
                path: path.to_owned(),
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
    let mut archive = match package::open(path) {
        Ok(archive) => archive,
        Err(error) if is_package_file => return refuse(contents, error.into()),
        Err(error) => {
            warn!(path = %path.display(), %error, "cannot read a ZIP archive");
            return error != PackageError::Unreadable;
        }
    };
    // A package renamed to `.zip` is still a package.
    if is_package_file || package::is_package(&archive) {
        let file_size = fs::metadata(path).map_or(0, |metadata| metadata.len());
        let package = match package::read_package(&mut archive, systems) {
            Ok(package) => package,
            Err(error) => return refuse(contents, error.into()),
        };
        let mut names = None;
        let kind = package.game.kind;
        let game = match kind.system {
            // The manifest is the only one to say it, as such a disc is not read there.
            System::InDisc(Image::Chd) => Ok((kind.format(package.system), Vec::new())),
            _ => entry_game(&mut archive, &package.game, &mut names),
        };
        let (format, files) = match game {
            Ok(game) if game.0.system == package.system => game,
            Ok(_) => return refuse(contents, Reason::NotRecognised),
            Err(error) => return refuse(contents, error.into()),
        };
        contents.games.push(Candidate {
            title: package.title.clone(),
            size: size_of(package.game.size, &files),
            already_on_console: false,
            files,
            cover: package.cover.clone().or(beside),
            format,
            source: Source::Package {
                path: path.to_owned(),
                file_size,
                package,
            },
        });
        return true;
    }
    // The image beside an archive is the cover of the one game it holds.
    let (games, mut read) = package::games(&mut archive, systems);
    if !read {
        warn!(path = %path.display(), "cannot read all of a ZIP archive");
    }
    let alone = games.len() == 1;
    let mut names = None;
    let mut listed = 0;
    let mut examined = 0;
    let mut too_many = false;
    for (entry, cover) in games {
        if interrupt.get().is_some() {
            break;
        }
        if !matches!(entry.kind.system, System::Of(_)) {
            examined += 1;
            if examined > ARCHIVE_READ_LIMIT {
                too_many = true;
                continue;
            }
        }
        let (format, files) = match entry_game(&mut archive, &entry, &mut names) {
            Ok((format, _)) if !systems.contains(&format.system) => continue,
            Ok((_, files)) if listed + files.len() > ARCHIVE_FILES_LIMIT => {
                too_many = true;
                continue;
            }
            Ok(game) => game,
            Err(error) => {
                read &= error != PackageError::Unreadable;
                contents.refused.push(NotImported {
                    file: FileName::of_entry(path, &entry),
                    reason: error.into(),
                });
                continue;
            }
        };
        listed += files.len();
        contents.games.push(Candidate {
            title: title::clean(format::stem(&entry.name)),
            size: size_of(entry.size, &files),
            already_on_console: false,
            files,
            cover: cover.or_else(|| beside.clone().filter(|_| alone)),
            format,
            source: Source::ZipEntry {
                path: path.to_owned(),
                entry,
            },
        });
    }
    if too_many {
        refuse(contents, Reason::NotRecognised);
    }
    read
}

/// The files of the game whose entry file is `game` in `archive`, none for a
/// game of one file. `names` keeps the names of the archive from one game to the next.
fn entry_game(
    archive: &mut Archive,
    game: &Entry,
    names: &mut Option<Names<usize>>,
) -> Result<(GameFormat, Vec<GameFile>), PackageError> {
    if let System::Of(system) = game.kind.system {
        return Ok((game.kind.format(system), Vec::new()));
    }
    let names = match names {
        Some(names) => names,
        None => names.insert(package::names(archive)?),
    };
    let found = package::found(archive, game.index)?;
    let name = game.name.replace('\\', "/");
    let base = format::base_name(&name);
    let mut folder = ArchiveFolder::new(archive, names, &name[..name.len() - base.len()]);
    files::of_game(game.kind, base, &found, &mut folder)
}

/// The size of a game: of its one file, or of all its files.
fn size_of(one: u64, files: &[GameFile]) -> u64 {
    if files.is_empty() {
        return one;
    }
    files
        .iter()
        .fold(0, |size, file| size.saturating_add(file.found.size))
}
