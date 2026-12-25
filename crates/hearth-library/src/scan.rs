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
use std::path::{Path, PathBuf};

use hearth_games::{InstallerKind, SystemId};
use tracing::{debug, warn};

use crate::chd::DiscReader;
use crate::cover::{ArtFormat, Cover, Images};
use crate::disc::Image;
use crate::discs;
use crate::files::{self, ArchiveFolder, At, DriveFolder, Found, GameFile, Names};
use crate::format::{self, FileType, GameFormat, PACKAGE_EXTENSION, System, ZIP_EXTENSION};
use crate::installers;
use crate::interrupt::{Interrupt, REMOVAL_REPORTED_WITHIN};
use crate::library::{Library, Result};
use crate::package::{self, Archive, Entry, Package, PackageError};
use crate::pe::Product;
use crate::programs::{self, FoundRecipe};
use crate::recipe::{self, RECIPE_EXTENSION};
use crate::title;
use crate::updates::Destination;
use crate::windows;

/// Deepest folder level searched, the drive's root being level 0.
pub(crate) const MAX_DEPTH: usize = 16;

/// Most recipes taken from a drive.
const RECIPES_LIMIT: usize = 500;

/// Most files listed for the games of several files of one archive, whose sheets may each
/// name the same ones.
const ARCHIVE_FILES_LIMIT: usize = 10_000;

/// Most games of one archive that are read to know more than their extension says. Each
/// may have to be unpacked as far as 16 MB.
const ARCHIVE_READ_LIMIT: usize = 1_000;

/// A game found on a drive.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Candidate {
    pub(crate) title: String,
    pub(crate) size: u64,
    pub(crate) already_on_console: bool,
    pub(crate) format: GameFormat,
    pub(crate) source: Source,
    /// The files of a game of several, the one the engine opens first; empty for a game of
    /// one file.
    pub(crate) files: Vec<GameFile>,
    pub(crate) cover: Option<Cover>,
    pub(crate) destination: Destination,
}

/// Where a game is. That of a set of discs without a list is where its first disc is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Source {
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
        product: Product,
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

    pub(crate) fn path(&self) -> &Path {
        match &self.source {
            Source::File { path }
            | Source::Folder { path }
            | Source::Installer { path, .. }
            | Source::ZipEntry { path, .. }
            | Source::Package { path, .. } => path,
        }
    }

    /// The archive the game is in, if it is in one.
    pub(crate) fn open_archive(&self) -> Result<Option<Archive>, PackageError> {
        match &self.source {
            Source::File { .. } | Source::Folder { .. } | Source::Installer { .. } => Ok(None),
            Source::ZipEntry { path, .. } | Source::Package { path, .. } => {
                package::open(path).map(Some)
            }
        }
    }

    /// The name and size that identify the source for the duplicate heuristic.
    pub(crate) fn source_key(&self) -> (String, u64) {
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
    /// "Doesn't go with" the game that it was for: its installer fails over it, or changes
    /// nothing of it.
    DoesNotGoWith,
    /// It goes after another one for the same game, which was not added.
    AfterAnother,
    /// The game that it is for is open.
    GameOpen,
    /// Its installer leaves no game, and may be for one of those on the console.
    ForWhichGame,
    /// "Can't be installed here": its installer leaves no game; or what a recipe
    /// downloads is not what the recipe says, or does not go together.
    NotInstalled,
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
    /// The title of the game on the console that it was for.
    pub game: Option<String>,
}

impl NotImported {
    pub(crate) fn new(file: FileName, reason: Reason) -> Self {
        Self {
            file,
            reason,
            game: None,
        }
    }
}

/// What a drive holds.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct DriveContents {
    /// New games by title, then games already on the console by title. Files of the same
    /// name and size are listed once.
    pub games: Vec<Candidate>,
    /// The recipes, by title.
    pub recipes: Vec<FoundRecipe>,
    /// Packages, game files, folders of Windows games and recipes that Hearth cannot take.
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
        let mut examined: Vec<Examined> = Vec::new();
        let mut windows_games = Vec::new();
        let mut programs = Vec::new();
        let mut recipes = Vec::new();
        let installs = self.installers.is_some() && systems.contains(&SystemId::Pc);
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
                if kind.is_dir() && depth < MAX_DEPTH {
                    folders.push((name, entry.path()));
                } else if kind.is_file() {
                    images.add(&name, entry.path());
                    if installs && installers::may_be_installer(&name) {
                        beside.push((name.clone(), entry.path()));
                    }
                    if systems.contains(&SystemId::Native)
                        && format::extension_of(&name).as_deref() == Some(RECIPE_EXTENSION)
                    {
                        recipes.push(entry.path());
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
                set.contents.games = join(
                    discs,
                    |name| cover_of(images.beside(name), At::File),
                    &mut set.contents.refused,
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
                Ok(game) => installer.contents.games.extend(game),
                Err(error) => {
                    warn!(path = %installer.path.display(), ?error, "cannot read a program");
                    unread |= error == PackageError::Unreadable;
                }
            }
            examined.push(installer);
        }

        let mut contents = DriveContents::default();
        let mut read = Vec::new();
        for path in recipes {
            if interrupt.get().is_some() {
                return Ok(None);
            }
            if read.len() == RECIPES_LIMIT {
                warn!("the drive has too many recipes: the others are left out");
                break;
            }
            match recipe::read_with_digest(&path) {
                Ok((recipe, _)) if recipe.claim_to_be_hearths().is_some() => {
                    contents
                        .refused
                        .push(NotImported::new(FileName::of(&path), Reason::NotRecognised));
                }
                Ok((recipe, digest)) => read.push((path, recipe, digest)),
                Err(error) => {
                    warn!(path = %path.display(), %error, "cannot take a recipe");
                    let reason = Reason::from(error);
                    unread |= reason == Reason::Unreadable;
                    contents
                        .refused
                        .push(NotImported::new(FileName::of(&path), reason));
                }
            }
        }
        let recipes: Vec<_> = read.iter().map(|(_, recipe, _)| recipe).collect();
        let Some(parts) = programs::find_parts(&recipes, mounts, interrupt) else {
            return Ok(None);
        };
        contents.recipes = read
            .into_iter()
            .zip(parts)
            .map(|((path, recipe, digest), parts)| FoundRecipe {
                path,
                digest,
                recipe,
                parts,
            })
            .collect();
        let brought: HashSet<_> = contents
            .recipes
            .iter()
            .flat_map(FoundRecipe::brought)
            .collect();
        examined.retain(|found| !brought.contains(found.path.as_path()));

        // The last file may have ended early.
        if interrupt.get().is_some() {
            return Ok(None);
        }
        // What could not be read may be the start of a removal.
        if unread && interrupt.wait(REMOVAL_REPORTED_WITHIN).is_some() {
            return Ok(None);
        }

        for mut found in examined {
            contents.games.append(&mut found.contents.games);
            contents.refused.append(&mut found.contents.refused);
        }

        // Of files with the same name and size, listed once, one with an image beside it
        // is kept.
        contents.games.sort_by_key(|game| game.cover.is_none());
        let mut seen = HashSet::new();
        contents.games.retain(|game| seen.insert(game.source_key()));
        let on_console = self.windows_games()?;
        for game in &mut contents.games {
            let (name, size) = game.source_key();
            game.already_on_console = self.has_source(&name, size, &on_console)?;
            if !game.already_on_console {
                game.destination.game = Self::destination(game, &on_console);
            }
        }
        contents
            .games
            .sort_by_cached_key(|game| (game.already_on_console, game.title.to_lowercase()));
        contents
            .recipes
            .sort_by_cached_key(|found| found.recipe.title.in_language("en").to_lowercase());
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

/// What was found at a path of the drive.
struct Examined {
    path: PathBuf,
    contents: DriveContents,
    /// A disc that this console runs is there, whether its game is complete or not.
    has_disc: bool,
}

impl Examined {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            contents: DriveContents::default(),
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
                    && (is_package
                        || found.has_disc
                        || found.contents.games.iter().any(is_console_game)))
        });
        if is_no_game {
            return true;
        }
        let mut game = Examined::new(self.dir.clone());
        let contents = &mut game.contents;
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
                destination: Destination::default(),
            }),
            Ok(None) => return true,
            Err(error) => {
                warn!(dir = %self.dir.display(), ?error, "cannot take the folder of a game");
                read = error != PackageError::Unreadable;
                contents
                    .refused
                    .push(NotImported::new(FileName::of(&self.dir), error.into()));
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
    game: Result<(Candidate, Found), NotImported>,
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
    refused: &mut Vec<NotImported>,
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
        contents,
        has_disc,
    } = examined;
    let path = path.as_path();
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let beside = cover_of(images.beside(&name), At::File);
    let refuse = |contents: &mut DriveContents, reason: Reason| {
        contents
            .refused
            .push(NotImported::new(FileName::of(path), reason));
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
            Err(error) if is_disc(kind) => {
                discs.push(Disc {
                    name,
                    game: Err(NotImported::new(FileName::of(path), error.into())),
                });
                return error != PackageError::Unreadable;
            }
            Err(error) => return refuse(contents, error.into()),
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
            destination: Destination::default(),
        };
        if is_disc(kind) && format.system == discs::SYSTEM {
            *has_disc = true;
            discs.push(Disc {
                name,
                game: Ok((game, found)),
            });
        } else {
            contents.games.push(game);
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
            _ => package::found(&mut archive, package.game.index)
                .and_then(|found| entry_game(&mut archive, &package.game, &found, &mut names)),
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
            destination: Destination::default(),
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
            Err(error) => return refuse(contents, error.into()),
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
            let (mut folder, name) = folder_of(&mut archive, names, &entry.name);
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
        let game = package::found(&mut archive, entry.index)
            .and_then(|found| Ok((entry_game(&mut archive, &entry, &found, &mut names)?, found)));
        let ((format, files), found) = match game {
            Ok(((format, _), _)) if !systems.contains(&format.system) => continue,
            Ok(((_, files), _)) if listed + files.len() > ARCHIVE_FILES_LIMIT => {
                too_many = true;
                continue;
            }
            Ok(game) => game,
            Err(error) => {
                read &= error != PackageError::Unreadable;
                let refusal = NotImported::new(FileName::of_entry(path, &entry), error.into());
                if is_disc(kind) {
                    discs.push(Disc {
                        name: entry.name,
                        game: Err(refusal),
                    });
                } else {
                    contents.refused.push(refusal);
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
            destination: Destination::default(),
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
        &mut contents.refused,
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
    contents.games.extend(games);
    if too_many {
        refuse(contents, Reason::NotRecognised);
    }
    read
}

/// The files of the game whose entry file is `game` in `archive`, there at `found`, none for a
/// game of one file. `names` keeps the names of the archive from one game to the next.
fn entry_game(
    archive: &mut Archive,
    game: &Entry,
    found: &Found,
    names: &mut Option<Names<usize>>,
) -> Result<(GameFormat, Vec<GameFile>), PackageError> {
    if let System::Of(system) = game.kind.system {
        return Ok((game.kind.format(system), Vec::new()));
    }
    let names = match names {
        Some(names) => names,
        None => names.insert(package::names(archive)?),
    };
    let name = game.name.replace('\\', "/");
    let (mut folder, base) = folder_of(archive, names, &name);
    files::of_game(game.kind, base, found, &mut folder)
}

/// The folder of `archive` that holds the entry `name`, written with `/`, and the entry's
/// name in it.
fn folder_of<'a>(
    archive: &'a mut Archive,
    names: &'a Names<usize>,
    name: &'a str,
) -> (ArchiveFolder<'a>, &'a str) {
    let base = format::base_name(name);
    let folder = ArchiveFolder::new(archive, names, &name[..name.len() - base.len()]);
    (folder, base)
}

/// The size of a game: of its one file, or of all its files.
pub(crate) fn size_of(one: u64, files: &[GameFile]) -> u64 {
    if files.is_empty() {
        return one;
    }
    files
        .iter()
        .fold(0, |size, file| size.saturating_add(file.found.size))
}
