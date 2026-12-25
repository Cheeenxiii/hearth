//! Finding the games on a mounted drive.
//!
//! The scan walks the whole drive without hashing anything, so that the list of games is
//! known within seconds of the drive being mounted. Titles of raw files are cleaned file
//! names; a package gives its own. The folder of a Windows game is one game, unless there
//! are games for a console in it ([`crate::windows`]). A candidate whose file name and size
//! match the source of a game installed earlier is marked as already on the console (a
//! heuristic: the copy decides by game id). A game its console's keys still protect is
//! refused from its headers, before the player chooses it. Covers are found by name, as
//! [`crate::cover`] describes, and read only when shown.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use hearth_game::{InstallerKind, SystemId};
use tracing::{debug, warn};

use crate::chd::DiscReader;
use crate::cover::{ArtFormat, Cover, Images};
use crate::discs;
use crate::files::{self, ArchiveFolder, At, DriveFolder, Found, GameFile, Names};
use crate::format::{self, FileType, GameFormat, PACKAGE_EXTENSION, System, ZIP_EXTENSION};
use crate::installers;
use crate::interrupt::{Interrupt, REMOVAL_REPORTED_WITHIN};
use crate::package::{self, Archive, Entry, Package, PackageError};
use crate::title;
use crate::windows;

/// Deepest folder level of a drive that the console searches, the drive's root being level 0.
pub const MAX_DEPTH: usize = 16;

/// Most files listed for the games of several files of one archive, whose sheets may each
/// name the same ones.
const ARCHIVE_FILES_LIMIT: usize = 10_000;

/// Most games of one archive that are read to know more than their extension says. Each
/// may have to be unpacked as far as 16 MB.
const ARCHIVE_READ_LIMIT: usize = 1_000;

/// A game found on a drive.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Candidate {
    pub title: String,
    pub size: u64,
    pub already_on_console: bool,
    pub format: GameFormat,
    pub source: Source,
    /// The files of a game of several, the one the engine opens first; empty for a game of
    /// one file.
    pub files: Vec<GameFile>,
    pub cover: Option<Cover>,
}

/// Where a game is. That of a set of discs without a list is where its first disc is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Source {
    File {
        path: PathBuf,
    },
    /// The folder of a Windows game.
    Folder {
        path: PathBuf,
    },
    /// The installer of a Windows game.
    Installer {
        path: PathBuf,
        kind: InstallerKind,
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
    pub fn of(path: &Path) -> Self {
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

    pub fn system(&self) -> SystemId {
        self.format.system
    }

    /// Size of the game on the console, in bytes, as the drive declares it; for a game to be
    /// installed, that of its installer.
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
            Source::File { path }
            | Source::Folder { path }
            | Source::Installer { path, .. }
            | Source::Package { path, .. } => FileName::of(path),
            Source::ZipEntry { path, entry } => FileName::of_entry(path, entry),
        }
    }

    pub fn path(&self) -> &Path {
        match &self.source {
            Source::File { path }
            | Source::Folder { path }
            | Source::Installer { path, .. }
            | Source::ZipEntry { path, .. }
            | Source::Package { path, .. } => path,
        }
    }

    /// The archive the game is in, if it is in one.
    pub fn open_archive(&self) -> Result<Option<Archive>, PackageError> {
        match &self.source {
            Source::File { .. } | Source::Folder { .. } | Source::Installer { .. } => Ok(None),
            Source::ZipEntry { path, .. } | Source::Package { path, .. } => {
                package::open(path).map(Some)
            }
        }
    }

    /// The name and size that identify the source for the duplicate heuristic.
    pub fn source_key(&self) -> (String, u64) {
        match &self.source {
            Source::File { .. } | Source::Folder { .. } | Source::Installer { .. } => {
                (self.file_name().file, self.size)
            }
            Source::ZipEntry { entry, .. } => {
                (format::base_name(&entry.name).to_owned(), self.size)
            }
            Source::Package { file_size, .. } => (self.file_name().file, *file_size),
        }
    }
}

/// A file, or the folder of a Windows game, that is no game Hearth can take, and why.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Refused {
    pub file: FileName,
    pub reason: PackageError,
}

/// Where to look for games, and which.
#[derive(Clone, Copy)]
pub struct Search<'a> {
    /// The file systems of a drive, or any other folders.
    pub folders: &'a [PathBuf],
    /// How many levels of folders below these are searched.
    pub depth: usize,
    /// Whether these may be the folders of Windows games themselves, as no drive is.
    pub may_be_games: bool,
    /// The systems whose games are looked for.
    pub systems: &'a [SystemId],
    /// Whether the installers of Windows games count as games.
    pub installers: bool,
    /// An extension whose files are listed too, for the caller to read.
    pub listed: Option<&'a str>,
    /// The program that runs [`read_disc`](crate::read_disc).
    pub disc_reader: &'a Path,
}

/// What was found.
#[derive(Default)]
pub struct Findings {
    /// What each path holds that was examined.
    pub examined: Vec<Examined>,
    /// The files of the extension asked for.
    pub listed: Vec<PathBuf>,
    /// Something could not be read.
    pub unread: bool,
}

impl Findings {
    /// The games found, by title, and what cannot be one. Files with the same name and size
    /// are listed once.
    pub fn into_games(self) -> (Vec<Candidate>, Vec<Refused>) {
        let mut games = Vec::new();
        let mut refused = Vec::new();
        for mut found in self.examined {
            games.append(&mut found.games);
            refused.append(&mut found.refused);
        }
        // One with an image beside it is kept.
        games.sort_by_key(|game| game.cover.is_none());
        let mut seen = HashSet::new();
        games.retain(|game| seen.insert(game.source_key()));
        games.sort_by_cached_key(|game| game.title.to_lowercase());
        (games, refused)
    }
}

impl Search<'_> {
    /// Looks for the games, calling `checked` with the number of game files, packages and ZIP
    /// archives examined so far. `None` when `interrupt` was set. Fails only when none of the
    /// folders can be read; unreadable folders below them are logged and skipped. Reads the
    /// disk: call it off the UI thread.
    pub fn run(
        self,
        interrupt: &Interrupt,
        mut checked: impl FnMut(u64),
    ) -> io::Result<Option<Findings>> {
        let Self {
            folders: mounts,
            systems,
            ..
        } = self;
        let mut examined: Vec<Examined> = Vec::new();
        let mut windows_games = Vec::new();
        let mut programs = Vec::new();
        let mut listed = Vec::new();
        let installs = self.installers && systems.contains(&SystemId::Pc);
        let mut files = 0;
        let mut pending: Vec<_> = mounts
            .iter()
            .map(|mount| {
                let cover = self.may_be_games.then(|| cover_of_folder(mount)).flatten();
                (mount.clone(), 0, cover)
            })
            .collect();
        let mut unread_mounts = 0;
        let mut unread = false;
        let disc_reader = DiscReader {
            program: self.disc_reader,
            interrupt,
        };
        // The discs that a list names, which may be in folders not yet read.
        let mut claimed = HashSet::new();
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
                                None => Err(error),
                            };
                        }
                    }
                    examined.push(Examined {
                        passed_over: Some(PackageError::Unreadable),
                        ..Examined::new(dir)
                    });
                    continue;
                }
            };
            // The drive itself is no game's folder, whatever programs are on it.
            if (depth > 0 || self.may_be_games) && systems.contains(&SystemId::Pc) {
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
            let mut beside = Vec::new();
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
                if kind.is_dir() && depth < self.depth {
                    folders.push((name, entry.path()));
                } else if kind.is_file() {
                    images.add(&name, entry.path());
                    if installs && installers::may_be_installer(&name) {
                        beside.push((name.clone(), entry.path()));
                    }
                    if self.listed.is_some()
                        && format::extension_of(&name).as_deref() == self.listed
                    {
                        listed.push(entry.path());
                    }
                    if may_hold_games(&name) {
                        found.push((name, entry.path()));
                    }
                }
            }
            for (name, path) in folders {
                let cover = cover_of(images.beside_folder(&name), At::File);
                pending.push((path, depth + 1, cover));
            }
            programs.extend(beside.into_iter().map(|(name, path)| {
                let cover = cover_of(images.beside(&name), At::File);
                (path, cover)
            }));
            if systems.contains(&discs::SYSTEM) {
                found.retain(|(name, _)| {
                    !is_list(name)
                        || interrupt.get().is_none()
                            && discs::claim(name, &mut folder, &mut claimed)
                });
                found.retain(|(_, path)| !claimed.contains(&At::File(path.clone())));
            }
            let mut discs = Vec::new();
            for (_, path) in found {
                if interrupt.get().is_some() {
                    return Ok(None);
                }
                files += 1;
                let mut file = Examined::new(path);
                unread |= !examine(
                    &mut file,
                    systems,
                    &mut folder,
                    &images,
                    interrupt,
                    &mut discs,
                );
                examined.push(file);
                checked(files);
            }
            // What they are together is found where the first one is.
            if let Some(path) = discs.first().map(|disc| dir.join(&disc.name)) {
                let mut set = Examined::new(path);
                set.games = join(
                    discs,
                    |name| cover_of(images.beside(name), At::File),
                    &mut set.refused,
                );
                examined.push(set);
            }
        }

        // The list may be outside the folder of the discs, which were not examined.
        for disc in claimed {
            let At::File(path) = disc else { continue };
            if interrupt.get().is_some() {
                return Ok(None);
            }
            if windows_games.iter().any(|game| path.starts_with(&game.dir))
                && is_console_disc(&path, disc_reader)
            {
                examined.push(Examined {
                    has_disc: true,
                    ..Examined::new(path)
                });
            }
        }
        for game in windows_games {
            if interrupt.get().is_some() {
                return Ok(None);
            }
            unread |= !game.examine(&mut examined, interrupt);
        }
        for (path, cover) in programs {
            if interrupt.get().is_some() {
                return Ok(None);
            }
            let is_of_a_game = examined
                .iter()
                .any(|found| path != found.path && path.starts_with(&found.path));
            if is_of_a_game {
                continue;
            }
            let mut installer = Examined::new(path);
            match installers::examine(installer.path.clone(), cover) {
                Ok(game) => installer.games.extend(game),
                Err(error) => {
                    warn!(path = %installer.path.display(), ?error, "cannot read a program");
                    unread |= error == PackageError::Unreadable;
                }
            }
            examined.push(installer);
        }
        Ok(Some(Findings {
            examined,
            listed,
            unread,
        }))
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

/// What was found at a path of the drive.
pub struct Examined {
    pub path: PathBuf,
    pub games: Vec<Candidate>,
    pub refused: Vec<Refused>,
    /// Why nothing was looked for in a folder or an archive that may hold games.
    pub passed_over: Option<PackageError>,
    /// A disc that this console runs is there, whether its game is complete or not.
    has_disc: bool,
}

impl Examined {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            games: Vec::new(),
            refused: Vec::new(),
            passed_over: None,
            has_disc: false,
        }
    }
}

/// Whether the file at `path` is a disc that may be one of a set.
fn is_console_disc(path: &Path, disc_reader: DiscReader<'_>) -> bool {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return false;
    };
    let name = name.to_string_lossy();
    let (Some(kind), Ok(metadata)) = (format::file_type(&name), fs::metadata(path)) else {
        return false;
    };
    let found = Found::on_drive(path.to_owned(), &metadata);
    let mut folder = DriveFolder::new(dir.to_owned(), disc_reader);
    is_disc(kind)
        && files::of_game(kind, &name, &found, &mut folder)
            .is_ok_and(|(format, _)| format.system == discs::SYSTEM)
}

/// Whether such a file is one disc.
fn is_disc(kind: FileType) -> bool {
    matches!(kind.system, System::InDisc(_))
}

/// Whether a file of this name lists the discs of a set.
fn is_list(name: &str) -> bool {
    format::file_type(name).is_some_and(|kind| kind.system == System::Set)
}

/// The cover in an image found beside a game.
fn cover_of<T: Clone>(image: Option<(&T, ArtFormat)>, at: impl Fn(T) -> At) -> Option<Cover> {
    image.map(|(image, art)| Cover {
        at: at(image.clone()),
        art,
        declared: false,
    })
}

/// The image beside the folder `dir` with its name.
fn cover_of_folder(dir: &Path) -> Option<Cover> {
    let mut images = Images::default();
    for entry in fs::read_dir(dir.parent()?).ok()?.flatten() {
        images.add(&entry.file_name().to_string_lossy(), entry.path());
    }
    let name = dir.file_name()?.to_string_lossy();
    cover_of(images.beside_folder(&name), At::File)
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
    /// packages, or games or discs for a console. False when the drive failed a read.
    fn examine(self, examined: &mut Vec<Examined>, interrupt: &Interrupt) -> bool {
        let is_no_game = examined.iter().any(|found| {
            let is_console_game =
                |game: &Candidate| windows::is_console_game(game.format.extension, game.size);
            let is_package = found
                .path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case(PACKAGE_EXTENSION));
            self.dir.starts_with(&found.path)
                || (found.path.starts_with(&self.dir)
                    && (is_package || found.has_disc || found.games.iter().any(is_console_game)))
        });
        if is_no_game {
            return true;
        }
        let mut game = Examined::new(self.dir.clone());
        let mut read = true;
        let files = self
            .program
            .and_then(|program| windows::files_of(&self.dir, &program, interrupt));
        match files {
            Ok(Some(files)) => game.games.push(Candidate {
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
                game.refused.push(Refused {
                    file: FileName::of(&self.dir),
                    reason: error,
                });
            }
        }
        examined.retain(|found| !found.path.starts_with(&self.dir));
        examined.push(game);
        read
    }
}

/// A disc file, which may be one of a set.
struct Disc {
    /// Its name with its folder, which are written with `/`.
    name: String,
    /// The game it is alone, and its own file, or why it is none.
    game: Result<(Candidate, Found), Refused>,
}

impl Disc {
    /// Its files, its own first.
    fn files(&self) -> Option<Vec<GameFile>> {
        let (game, found) = self.game.as_ref().ok()?;
        if !game.files.is_empty() {
            return Some(game.files.clone());
        }
        Some(vec![GameFile {
            path: format::base_name(&self.name).to_owned(),
            found: found.clone(),
            data: true,
        }])
    }
}

/// The games that `discs` are, those of a set together. A set with a disc that is refused
/// is refused under the name of that disc. `cover` gives the image that shares a name.
fn join(
    discs: Vec<Disc>,
    cover: impl Fn(&str) -> Option<Cover>,
    refused: &mut Vec<Refused>,
) -> Vec<Candidate> {
    let names: Vec<_> = discs.iter().map(|disc| disc.name.as_str()).collect();
    let mut games = Vec::new();
    let mut of_a_set = HashSet::new();
    for set in discs::sets(&names) {
        let files: Option<Vec<_>> = set.discs.iter().map(|&disc| discs[disc].files()).collect();
        if let Some(files) = files {
            // Discs whose files the console could not keep together stay apart.
            let Ok(files) = discs::of_set(files) else {
                continue;
            };
            let Ok((first, _)) = &discs[set.discs[0]].game else {
                continue;
            };
            games.push(Candidate {
                size: size_of(0, &files),
                files,
                format: GameFormat::SET,
                cover: cover(&set.name).or_else(|| first.cover.clone()),
                ..first.clone()
            });
        }
        of_a_set.extend(set.discs);
    }
    for (index, disc) in discs.into_iter().enumerate() {
        match disc.game {
            Err(reason) => refused.push(reason),
            Ok((game, _)) if !of_a_set.contains(&index) => games.push(game),
            Ok(_) => {}
        }
    }
    games
}

/// Adds what the file `examined` holds to it, or to `discs` when it is a disc that may be
/// one of a set; false when the drive failed a read. `images` are those of its `folder`.
/// Ends early once `interrupt` is set.
fn examine(
    examined: &mut Examined,
    systems: &[SystemId],
    folder: &mut DriveFolder<'_>,
    images: &Images<PathBuf>,
    interrupt: &Interrupt,
    discs: &mut Vec<Disc>,
) -> bool {
    let Examined {
        path,
        games: found_games,
        refused,
        passed_over,
        has_disc,
    } = examined;
    let path = path.as_path();
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let beside = cover_of(images.beside(&name), At::File);
    let refuse = |refused: &mut Vec<Refused>, reason: PackageError| {
        refused.push(Refused {
            file: FileName::of(path),
            reason,
        });
        reason != PackageError::Unreadable
    };

    if let Some(kind) = format::file_type(&name) {
        if !kind.may_be_for(systems) {
            return true;
        }
        let Ok(metadata) = fs::metadata(path) else {
            return refuse(refused, PackageError::Unreadable);
        };
        let found = Found::on_drive(path.to_owned(), &metadata);
        let (format, files) = match files::of_game(kind, &name, &found, folder) {
            Ok(game) => game,
            Err(error) if is_disc(kind) => {
                discs.push(Disc {
                    name,
                    game: Err(Refused {
                        file: FileName::of(path),
                        reason: error,
                    }),
                });
                return error != PackageError::Unreadable;
            }
            Err(error) => return refuse(refused, error),
        };
        if !systems.contains(&format.system) {
            return true;
        }
        let game = Candidate {
            title: title::clean(format::stem(&name)),
            size: size_of(metadata.len(), &files),
            already_on_console: false,
            files,
            format,
            source: Source::File {
                path: path.to_owned(),
            },
            cover: beside,
        };
        if is_disc(kind) && format.system == discs::SYSTEM {
            *has_disc = true;
            discs.push(Disc {
                name,
                game: Ok((game, found)),
            });
        } else {
            found_games.push(game);
        }
        return true;
    }

    let extension = format::extension_of(&name);
    let is_package_file = extension.as_deref() == Some(PACKAGE_EXTENSION);
    if !is_package_file && extension.as_deref() != Some(ZIP_EXTENSION) {
        return true;
    }
    let mut archive = match package::open(path) {
        Ok(archive) => archive,
        Err(error) if is_package_file => return refuse(refused, error),
        Err(error) => {
            warn!(path = %path.display(), %error, "cannot read a ZIP archive");
            *passed_over = Some(error);
            return error != PackageError::Unreadable;
        }
    };
    // A package renamed to `.zip` is still a package.
    if is_package_file || package::is_package(&archive) {
        let file_size = fs::metadata(path).map_or(0, |metadata| metadata.len());
        let package = match package::read_package(&mut archive, systems) {
            Ok(package) => package,
            Err(error) => return refuse(refused, error),
        };
        let game = match &package.folder {
            Some(folder) => windows::files_in_archive(&mut archive, folder, &package.game.name)
                .map(|files| (windows::FORMAT, files)),
            None => package::found(&mut archive, package.game.index).and_then(|found| {
                let system = Some(package.system);
                entry_game(&mut archive, &package.game, &found, &mut None, system)
            }),
        };
        let (format, files) = match game {
            Ok(game) if game.0.system == package.system => game,
            Ok(_) => return refuse(refused, PackageError::NotRecognised),
            Err(error) => return refuse(refused, error),
        };
        found_games.push(Candidate {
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
    let (mut entries, images, mut read) = package::games(&mut archive, systems);
    if !read {
        warn!(path = %path.display(), "cannot read all of a ZIP archive");
    }
    for entry in &mut entries {
        entry.name = entry.name.replace('\\', "/");
    }
    let mut names = None;
    let mut too_many = false;
    if entries.iter().any(|entry| is_list(&entry.name)) {
        let names = match package::names(&mut archive) {
            Ok(read) => names.insert(read),
            Err(error) => return refuse(refused, error),
        };
        let mut claimed = HashSet::new();
        let mut lists = 0;
        entries.retain(|entry| {
            if is_list(&entry.name) {
                lists += 1;
                too_many |= lists > ARCHIVE_READ_LIMIT;
                if too_many || interrupt.get().is_some() {
                    return false;
                }
            }
            let (mut folder, name) = folder_of(&mut archive, names, &entry.name, None);
            !is_list(name) || discs::claim(name, &mut folder, &mut claimed)
        });
        entries.retain(|entry| !claimed.contains(&At::Entry(entry.index)));
    }
    let count = entries.len();
    let mut games = Vec::new();
    let mut discs = Vec::new();
    let mut listed = 0;
    let mut examined = 0;
    for entry in entries {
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
        let kind = entry.kind;
        let game = package::found(&mut archive, entry.index).and_then(|found| {
            Ok((
                entry_game(&mut archive, &entry, &found, &mut names, None)?,
                found,
            ))
        });
        let ((format, files), found) = match game {
            Ok(((format, _), _)) if !systems.contains(&format.system) => continue,
            Ok(((_, files), _)) if listed + files.len() > ARCHIVE_FILES_LIMIT => {
                too_many = true;
                continue;
            }
            Ok(game) => game,
            Err(error) => {
                read &= error != PackageError::Unreadable;
                let refusal = Refused {
                    file: FileName::of_entry(path, &entry),
                    reason: error,
                };
                if is_disc(kind) {
                    discs.push(Disc {
                        name: entry.name,
                        game: Err(refusal),
                    });
                } else {
                    refused.push(refusal);
                }
                continue;
            }
        };
        listed += files.len();
        let name = entry.name.clone();
        let game = Candidate {
            title: title::clean(format::stem(&name)),
            size: size_of(entry.size, &files),
            already_on_console: false,
            files,
            cover: cover_of(images.beside(&name), At::Entry),
            format,
            source: Source::ZipEntry {
                path: path.to_owned(),
                entry,
            },
        };
        if is_disc(kind) && format.system == discs::SYSTEM {
            *has_disc = true;
            discs.push(Disc {
                name,
                game: Ok((game, found)),
            });
        } else {
            games.push(game);
        }
    }
    let apart = count - discs.len();
    let joined = join(
        discs,
        |name| cover_of(images.beside(name), At::Entry),
        refused,
    );
    // The image beside an archive is the cover of the one game it holds.
    let alone = apart + joined.len() == 1;
    games.extend(joined);
    if alone
        && let Some(game) = games.first_mut()
        && game.cover.is_none()
    {
        game.cover = beside;
    }
    found_games.extend(games);
    if too_many {
        refuse(refused, PackageError::NotRecognised);
    }
    read
}

/// The files of the game whose entry file is `game` in `archive`, there at `found`, none for a
/// game of one file. `names` keeps the names of the archive from one game to the next, and
/// `system` is what a package says of its console.
fn entry_game(
    archive: &mut Archive,
    game: &Entry,
    found: &Found,
    names: &mut Option<Names<usize>>,
    system: Option<SystemId>,
) -> Result<(GameFormat, Vec<GameFile>), PackageError> {
    if let System::Of(system) = game.kind.system {
        return Ok((game.kind.format(system), Vec::new()));
    }
    let names = match names {
        Some(names) => names,
        None => names.insert(package::names(archive)?),
    };
    let name = game.name.replace('\\', "/");
    let (mut folder, base) = folder_of(archive, names, &name, system);
    files::of_game(game.kind, base, found, &mut folder)
}

/// The folder of `archive` that holds the entry `name`, written with `/`, and the entry's
/// name in it.
fn folder_of<'a>(
    archive: &'a mut Archive,
    names: &'a Names<usize>,
    name: &'a str,
    system: Option<SystemId>,
) -> (ArchiveFolder<'a>, &'a str) {
    let base = format::base_name(name);
    let folder = ArchiveFolder::new(archive, names, &name[..name.len() - base.len()], system);
    (folder, base)
}

/// The size of a game: of its one file, or of all its files.
pub fn size_of(one: u64, files: &[GameFile]) -> u64 {
    if files.is_empty() {
        return one;
    }
    files
        .iter()
        .fold(0, |size, file| size.saturating_add(file.found.size))
}
