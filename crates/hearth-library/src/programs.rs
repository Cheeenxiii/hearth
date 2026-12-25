//! Native games and apps, installed from recipes
//! ([ADR 0041](../../../docs/adr/0041-recipes.md#installing)): what a drive has of one, and
//! putting it together in the library.
//!
//! The directory `content/` of such a program is what `hearth-native` runs
//! (`protocols/engine-manifest.md`). It is put together in `incoming/copy/`, beside
//! `work/`, which holds the downloads and is deleted before the program is moved.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::slice;
use std::sync::atomic::Ordering;
use std::time::SystemTime;

use hearth_games::{GameId, SystemId};
use hearth_recipe::{Content, Download, Kind, Layer, LayerPath, Offered, PlayerFile, Recipe};
use tracing::{info, warn};

use crate::cover::ArtFormat;
use crate::files::{At, GameFile};
use crate::format;
use crate::import::{self, COPY_STAGING, CopyFailure, Failure, ImportEnd, Staging};
use crate::interrupt::{Interrupt, Interruption, REMOVAL_REPORTED_WITHIN};
use crate::library::{
    CONTENT_DIR, Error, Game, Installed, Library, ProgramRecord, Result, lock, remove_tree,
};
use crate::limits::ENTRIES_LIMIT;
use crate::package::{self, Archive};
use crate::places::{Place, Root};
use crate::preparation;
use crate::recipe::{self, RecipeFileError};
use crate::scan::{MAX_DEPTH, Reason};
use crate::tree::{self, Refusal, Unreadable};
use crate::unpack;
use crate::windows;

/// The directories of `content/`: what the recipe brings, what the player supplied, and of
/// that, what has no place in the program.
const BROUGHT_DIR: &str = "content";
const SUPPLIED_DIR: &str = "files";
const GIVEN_DIR: &str = "files/given";

/// Where a recipe came from, as the table `programs` has it: a file on a drive. A program is
/// only updated without a question from where it came.
const FROM_A_DRIVE: &str = "drive";

/// A recipe on a drive.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FoundRecipe {
    pub path: PathBuf,
    /// The SHA-256 of its file: another recipe can have the same id and revision.
    pub digest: [u8; 32],
    pub recipe: Recipe,
    pub parts: Parts,
}

impl FoundRecipe {
    /// The program's cover, PNG or JPEG. `None` when the recipe has none or it cannot be read.
    /// Reads the drive: call it off the UI thread.
    pub fn read_cover(&self) -> Option<Vec<u8>> {
        recipe::read_cover(&self.path)
            .inspect_err(|error| warn!(path = %self.path.display(), %error, "cannot read a cover"))
            .ok()
            .flatten()
    }

    /// How many of its downloads and of the player's files `supplied` its drive has.
    pub fn brings(&self, supplied: &BTreeMap<String, PathBuf>) -> usize {
        let downloads = self
            .parts
            .downloads
            .iter()
            .filter(|found| !found.is_empty());
        let files = self.recipe.files.iter().zip(&self.parts.offered);
        let files = files.filter(|(file, offered)| {
            let path = supplied.get(&file.id);
            path.is_some_and(|path| offered.contains(path))
        });
        downloads.count() + files.count()
    }

    /// The files on the drive that are its downloads, by their size and their name.
    pub(crate) fn brought(&self) -> impl Iterator<Item = &Path> {
        let downloads = self.recipe.downloads.iter().zip(&self.parts.downloads);
        downloads.flat_map(|(download, found)| {
            let paths = found.iter().map(PathBuf::as_path);
            paths.filter(|path| has_name_of(path, download))
        })
    }
}

/// The files on the drives that may be what a recipe needs.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Parts {
    /// For each download, those of its size, the ones with its name first.
    pub downloads: Vec<Vec<PathBuf>>,
    /// For each file that the player supplies, what the recipe describes, by path.
    pub offered: Vec<Vec<PathBuf>>,
}

/// What the console has for a recipe, which the player is told before it is installed.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Prospect {
    /// The program whose place it takes.
    pub known: Option<KnownProgram>,
    /// For each file that the player supplies, what the games of the library hold of it.
    pub offered: Vec<Vec<FromGame>>,
    /// Where it goes.
    pub place: Place,
    pub sizes: InstallSizes,
}

/// A file, or a folder, of a game of the library.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FromGame {
    pub title: String,
    pub path: PathBuf,
}

/// The bytes of an installation.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct InstallSizes {
    /// Those copied: what is already on the storage is linked.
    pub copied: u64,
    /// Those written to the storage in all, what is unpacked and prepared included.
    pub room: u64,
}

/// How far an installation is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InstallProgress {
    /// `copied` of `total` bytes are on the console.
    Copying { copied: u64, total: u64 },
    /// Everything was copied, and is put together.
    Assembling,
    /// The program prepares the player's files, and says that it is so far, in thousandths.
    Preparing(u32),
}

/// Why a program was not installed.
#[derive(Debug)]
pub enum NotInstalled {
    Interrupted(Interruption),
    /// The installer that the player answered ended without installing: what held it back
    /// still does.
    Closed,
    /// No drive has this download, by its place in the recipe.
    LacksDownload(usize),
    /// The player did not supply this file, which the recipe requires.
    LacksFile(String),
    /// The drive does not have this file, which the player chose from one.
    DriveLacksFile(String),
    /// The program refused the player's files, and this is the end of what it said.
    Refused(String),
    Failed(Reason),
    Library(Error),
}

impl From<Failure> for NotInstalled {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Skip(reason) => Self::Failed(reason),
            Failure::Hold(_) => Self::Closed,
            Failure::End(ImportEnd::Interrupted(interruption), _) => {
                Self::Interrupted(interruption)
            }
            Failure::End(ImportEnd::StorageFull | ImportEnd::Completed, _) => {
                Self::Failed(Reason::NotEnoughSpace)
            }
            Failure::Library(error) => Self::Library(error),
        }
    }
}

impl From<Error> for NotInstalled {
    fn from(error: Error) -> Self {
        match error {
            Error::DriveAway => Self::Interrupted(Interruption::DriveRemoved),
            error => Self::Library(error),
        }
    }
}

impl From<io::Error> for NotInstalled {
    fn from(error: io::Error) -> Self {
        Self::Library(error.into())
    }
}

/// A tree of the library that could not be written; what an archive held is refused where it
/// is unpacked.
impl From<Refusal> for NotInstalled {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Io { error, .. } => CopyFailure::Write(error).at(Path::new("")).into(),
            refusal => {
                warn!(%refusal, "the parts of a program do not go together");
                Self::Failed(Reason::NotInstalled)
            }
        }
    }
}

impl From<RecipeFileError> for Reason {
    fn from(error: RecipeFileError) -> Self {
        use hearth_recipe::RecipeError;
        match error {
            RecipeFileError::Io(_) | RecipeFileError::Unreadable => Self::Unreadable,
            RecipeFileError::Archive => Self::Damaged,
            RecipeFileError::Recipe(RecipeError::NewerFormat(_)) => Self::NeedsNewerHearth,
            RecipeFileError::Recipe(_) | RecipeFileError::Content(_) => Self::NotRecognised,
        }
    }
}

/// Finds on the drives mounted at `mounts` what each of `recipes` needs. `None` once
/// `interrupt` is set. Blocks on the drives: call it off the UI thread.
pub fn find_parts(
    recipes: &[&Recipe],
    mounts: &[PathBuf],
    interrupt: &Interrupt,
) -> Option<Vec<Parts>> {
    let starts = mounts.iter().map(|mount| (mount.clone(), 0)).collect();
    find_parts_below(recipes, starts, interrupt)
}

/// The same in directories, each with how deep it is below its drive.
fn find_parts_below(
    recipes: &[&Recipe],
    mut pending: Vec<(PathBuf, usize)>,
    interrupt: &Interrupt,
) -> Option<Vec<Parts>> {
    let mut parts: Vec<_> = recipes
        .iter()
        .map(|recipe| Parts {
            downloads: vec![Vec::new(); recipe.downloads.len()],
            offered: vec![Vec::new(); recipe.files.len()],
        })
        .collect();
    if recipes.is_empty() {
        return Some(parts);
    }
    let wanted = Wanted::by(recipes);
    while let Some((directory, depth)) = pending.pop() {
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) => {
                warn!(dir = %directory.display(), %error, "cannot read a folder of the drive");
                continue;
            }
        };
        for entry in entries.flatten() {
            if interrupt.get().is_some() {
                return None;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if format::is_system_entry(&name) {
                continue;
            }
            if metadata.is_dir() && depth < MAX_DEPTH {
                pending.push((entry.path(), depth + 1));
            } else if metadata.is_file() {
                for &(recipe, index) in wanted.sizes.get(&metadata.len()).into_iter().flatten() {
                    let found = &mut parts[recipe].downloads[index];
                    if has_name_of(&entry.path(), &recipes[recipe].downloads[index]) {
                        found.insert(0, entry.path());
                        found.truncate(DOWNLOADS_KEPT);
                    } else if found.len() < DOWNLOADS_KEPT {
                        found.push(entry.path());
                    }
                }
                let extension = format::extension_of(&name);
                let by_extension = extension.and_then(|name| wanted.extensions.get(&name));
                let by_name = wanted.names.get(&name.to_lowercase());
                for &(recipe, index) in by_extension.into_iter().chain(by_name).flatten() {
                    let path = match recipes[recipe].files[index].offered {
                        // The drive itself is no folder of a game.
                        Offered::FolderWith(_) if depth == 0 => continue,
                        Offered::FolderWith(_) => directory.clone(),
                        Offered::Names(_) | Offered::Extensions(_) => entry.path(),
                    };
                    let offered = &mut parts[recipe].offered[index];
                    if offered.len() < OFFERED_LIMIT && !offered.contains(&path) {
                        offered.push(path);
                    }
                }
            }
        }
    }
    for parts in &mut parts {
        parts.offered.iter_mut().for_each(|found| found.sort());
    }
    Some(parts)
}

/// Most files of the size of a download that are kept, which its SHA-256 tells apart, and
/// most files that the player is offered for one.
const DOWNLOADS_KEPT: usize = 8;
const OFFERED_LIMIT: usize = 100;

/// What a walk looks for: the parts of recipes, each by the place of its recipe and its own
/// there.
#[derive(Default)]
struct Wanted {
    /// Downloads, by their size.
    sizes: HashMap<u64, Vec<(usize, usize)>>,
    /// Files of the player, by their name in lowercase or by their extension.
    names: HashMap<String, Vec<(usize, usize)>>,
    extensions: HashMap<String, Vec<(usize, usize)>>,
}

impl Wanted {
    fn by(recipes: &[&Recipe]) -> Self {
        let mut wanted = Self::default();
        for (place, recipe) in recipes.iter().enumerate() {
            for (index, download) in recipe.downloads.iter().enumerate() {
                let parts = wanted.sizes.entry(download.size).or_default();
                parts.push((place, index));
            }
            for (index, file) in recipe.files.iter().enumerate() {
                let (by, keys) = match &file.offered {
                    Offered::Names(names) => (&mut wanted.names, names.as_slice()),
                    Offered::FolderWith(name) => (&mut wanted.names, slice::from_ref(name)),
                    Offered::Extensions(extensions) => {
                        (&mut wanted.extensions, extensions.as_slice())
                    }
                };
                let keys: HashSet<_> = keys.iter().map(|key| key.to_lowercase()).collect();
                for key in keys {
                    by.entry(key).or_default().push((place, index));
                }
            }
        }
        wanted
    }
}

/// Whether a file on a drive has the name that its address gives a download.
fn has_name_of(path: &Path, download: &Download) -> bool {
    let name = download.url.rsplit('/').next();
    path.file_name().and_then(|name| name.to_str()) == name
}

/// Where the file `name` of the player's goes for `place`, below `content/`; `place` itself
/// without a name.
fn below(place: &LayerPath, name: &str) -> String {
    let directory = format!("{SUPPLIED_DIR}/{}", place.layer.as_str());
    [directory.as_str(), &place.path, name]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

/// A program that the console has or had, as another version of it finds it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct KnownProgram {
    pub kind: Kind,
    pub revision: u64,
    /// Whether it is installed and its files are there: its drive can be away. The saves of
    /// one that was removed can still be there.
    pub installed: bool,
    /// The player's files that it has and that the other version can use, by their ids.
    pub files: BTreeMap<String, PathBuf>,
}

/// Where the file that the player supplied for `file` is in the directory `content` of an
/// installed program.
fn supplied_in(content: &Path, file: &PlayerFile) -> Option<PathBuf> {
    match (&file.place, &file.offered) {
        (Some(hearth_recipe::Place::At(place)), _) => Some(content.join(below(place, ""))),
        (Some(hearth_recipe::Place::In(place)), Offered::Names(names)) => names
            .iter()
            .map(|name| content.join(below(place, name)))
            .find(|path| path.exists()),
        (Some(hearth_recipe::Place::In(_)), _) => None,
        (None, _) => fs::read_dir(content.join(GIVEN_DIR))
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            // An id has no dot.
            .find(|path| path.file_prefix().is_some_and(|id| id == file.id.as_str())),
    }
    .filter(|path| path.exists())
}

/// Whether what the player supplied for `old` serves for `new`: it is offered there too, and
/// its place has kept as much of its name as the new one needs.
fn serves(old: &PlayerFile, new: &PlayerFile) -> bool {
    let all_in = |old: &[String], new: &[String]| old.iter().all(|one| new.contains(one));
    let is_offered = match (&old.offered, &new.offered) {
        (Offered::Names(old), Offered::Names(new)) => all_in(old, new),
        (Offered::Extensions(old), Offered::Extensions(new)) => all_in(old, new),
        (Offered::FolderWith(old), Offered::FolderWith(new)) => return old == new,
        _ => false,
    };
    let has_name = match (&new.place, &old.place) {
        (Some(hearth_recipe::Place::At(_)), _)
        | (_, Some(hearth_recipe::Place::In(_)))
        | (None, None) => true,
        // Only the extension is left of a file without a place, and nothing of the others.
        (Some(hearth_recipe::Place::In(_)), _) | (None, Some(hearth_recipe::Place::At(_))) => false,
    };
    is_offered && has_name
}

/// A file, or a folder, that the player supplies.
struct Supplied<'a> {
    file: &'a PlayerFile,
    path: &'a Path,
    /// Where it goes below `content/`.
    to: String,
    /// The files to take, by their paths below `to`; that of a file is empty.
    files: Vec<GameFile>,
    /// Whether they are on the storage already, where they are linked.
    linked: bool,
}

impl<'a> Supplied<'a> {
    fn new(
        file: &'a PlayerFile,
        path: &'a Path,
        storage: u64,
        interrupt: &Interrupt,
    ) -> Result<Self, NotInstalled> {
        let fail = |error| NotInstalled::from(CopyFailure::Package(error).at(path));
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let metadata = fs::metadata(path).map_err(|error| fail(package::from_io(error)))?;
        let files =
            if metadata.is_dir() {
                windows::files_in(path, interrupt).map_err(fail)?.ok_or(
                    NotInstalled::Interrupted(interrupt.get().unwrap_or(Interruption::Stopped)),
                )?
            } else {
                vec![GameFile {
                    path: String::new(),
                    found: crate::files::Found::on_drive(path.to_owned(), &metadata),
                    data: true,
                }]
            };
        let to = match (&file.place, &file.offered) {
            (Some(hearth_recipe::Place::At(place)), _) => below(place, ""),
            (Some(hearth_recipe::Place::In(place)), Offered::Names(names)) => {
                let spelled = names
                    .iter()
                    .find(|one| one.to_lowercase() == name.to_lowercase());
                below(place, spelled.unwrap_or(&name))
            }
            (Some(hearth_recipe::Place::In(place)), _) => below(place, &name),
            (None, _) if metadata.is_dir() => format!("{GIVEN_DIR}/{}", file.id),
            (None, _) => match format::extension_of(&name) {
                Some(extension) => format!("{GIVEN_DIR}/{}.{extension}", file.id),
                None => format!("{GIVEN_DIR}/{}", file.id),
            },
        };
        Ok(Self {
            file,
            path,
            to,
            files,
            linked: metadata.dev() == storage,
        })
    }

    /// The sizes of those to copy.
    fn copied(&self) -> impl Iterator<Item = u64> {
        let copied = self.files.iter().filter(|_| !self.linked);
        copied.map(|file| file.found.size)
    }
}

/// What an installation copies, and how far it is.
struct Copying<'a> {
    interrupt: &'a Interrupt,
    progress: &'a mut dyn FnMut(InstallProgress),
    copied: u64,
    total: u64,
}

impl Copying<'_> {
    /// Copies the file `from`, of `size` bytes, to `to`, and returns its SHA-256.
    fn copy(&mut self, from: &Path, to: &Path, size: u64) -> Result<[u8; 32], Failure> {
        let (before, total) = (self.copied, self.total);
        let mut copy = || {
            let mut source = File::open(from).map_err(CopyFailure::Read)?;
            let mut target = File::create_new(to).map_err(CopyFailure::Write)?;
            import::copy(
                &mut source,
                &mut target,
                size,
                self.interrupt,
                &mut |copied| {
                    (self.progress)(InstallProgress::Copying {
                        copied: before + copied,
                        total,
                    });
                },
            )
        };
        let copied = copy().map_err(|failure| failure.at(from))?;
        self.copied += size;
        Ok(copied.sha256)
    }
}

impl Library {
    /// Installs the program of `found` at `place`, or where a version of it is, which it
    /// replaces. `supplied` has what the player supplies, a file or a folder for each id.
    /// The program must not run: the files under it would go. Blocks for as long as the copies take: call it off
    /// the UI thread.
    pub fn install_program(
        &self,
        found: &FoundRecipe,
        supplied: &BTreeMap<String, PathBuf>,
        place: Place,
        interrupt: &Interrupt,
        mut progress: impl FnMut(InstallProgress),
    ) -> Result<Game, NotInstalled> {
        let _import = lock(&self.import_lock);
        self.importing.store(true, Ordering::Relaxed);
        let installed = self
            .root_for(&found.recipe, place)
            .map_err(NotInstalled::from)
            .and_then(|root| {
                let installed = self.assemble(found, supplied, &root, interrupt, &mut progress);
                match installed {
                    // A write that fails does not tell a damaged drive from one that went.
                    Err(NotInstalled::Library(error)) if root.place != Place::Console => {
                        Err(match interrupt.wait(REMOVAL_REPORTED_WITHIN) {
                            Some(interruption) => NotInstalled::Interrupted(interruption),
                            None => NotInstalled::Library(error),
                        })
                    }
                    installed => installed,
                }
            });
        self.importing.store(false, Ordering::Relaxed);
        match installed {
            // A read that fails does not tell a damaged file from a drive that went.
            Err(NotInstalled::Failed(Reason::Unreadable)) => {
                Err(match interrupt.wait(REMOVAL_REPORTED_WITHIN) {
                    Some(interruption) => NotInstalled::Interrupted(interruption),
                    None => NotInstalled::Failed(Reason::Unreadable),
                })
            }
            installed => installed,
        }
    }

    /// The recipe of an installed program; `None` for another game, or one that is damaged.
    pub fn recipe(&self, game: &Game) -> Option<Recipe> {
        game.program?;
        let (recipe, _) = self.program_in(game.id, &self.root_of(game.place)?)?;
        Some(recipe)
    }

    /// The recipe and the cover of the program `id` under `root`; `None` when it is not
    /// there or is damaged.
    pub(crate) fn program_in(
        &self,
        id: GameId,
        root: &Root,
    ) -> Option<(Recipe, Option<ArtFormat>)> {
        let dir = root.game_dir(&id);
        let recipe = recipe_in(id, &dir)?;
        let cover = recipe.cover.as_deref().and_then(ArtFormat::of_name);
        let cover = cover.filter(|art| {
            match root.place {
                Place::Console => dir.join(art.file_name()),
                Place::Drive(_) => self.cover_path(&id, *art),
            }
            .is_file()
        });
        Some((recipe, cover))
    }

    /// The directories where the program of `recipe` goes: those of the version that is
    /// there, or those of `place`, whose drive must be connected.
    fn root_for(&self, recipe: &Recipe, place: Place) -> Result<Root, Error> {
        let known = self.game(&GameId::of_recipe(&recipe.id))?;
        known
            .and_then(|known| self.root_of(known.place))
            .or_else(|| self.root_of(place))
            .ok_or(Error::DriveAway)
    }

    /// What the console has of the program that `recipe` installs. A recipe from a drive
    /// takes the place of a program, and its saves, only once the player agreed. `None` for
    /// one the console never had.
    pub fn known_program(&self, recipe: &Recipe) -> Result<Option<KnownProgram>, Error> {
        let id = GameId::of_recipe(&recipe.id);
        let Some(record) = self.program_record(&id)? else {
            return Ok(None);
        };
        let place = self.place_of(&id)?.unwrap_or_default();
        let dir = self.root_of(place).map(|root| root.game_dir(&id));
        let present = dir.as_deref().and_then(|dir| recipe_in(id, dir));
        let content = dir.unwrap_or_default().join(CONTENT_DIR);
        let old_files = present.iter().flat_map(|present| &present.files);
        let files = old_files.filter_map(|old| {
            recipe
                .files
                .iter()
                .find(|new| new.id == old.id && serves(old, new))?;
            Some((old.id.clone(), supplied_in(&content, old)?))
        });
        Ok(Some(KnownProgram {
            kind: record.kind,
            revision: record.revision,
            installed: present.is_some(),
            files: files.collect(),
        }))
    }

    /// The program of the recipe `id` and its revision, while it is installed.
    pub fn installed_program(&self, id: &str) -> Result<Option<(Game, u64)>, Error> {
        let id = GameId::of_recipe(id);
        let record = self.program_record(&id)?;
        Ok(self.game(&id)?.zip(record.map(|record| record.revision)))
    }

    /// What the console has for `recipe`, whose program is asked for at `place`. Blocks on
    /// the storage: call it off the UI thread.
    pub fn prospect(&self, recipe: &Recipe, place: Place) -> Result<Prospect, Error> {
        let root = self.root_for(recipe, place)?;
        let mut offered = vec![Vec::new(); recipe.files.len()];
        for game in self.games()? {
            if game.program.is_some() || recipe.files.is_empty() {
                continue;
            }
            // The directory is that of the game, which a drive has below its root.
            let Some(root) = self.root_of(game.place) else {
                continue;
            };
            let content = vec![(root.game_dir(&game.id), 1)];
            let found = find_parts_below(&[recipe], content, &Interrupt::new());
            let of_game = found.into_iter().flatten().flat_map(|parts| parts.offered);
            for (offered, paths) in offered.iter_mut().zip(of_game) {
                let own = paths
                    .into_iter()
                    .filter(|path| Some(path) != game.cover.as_ref());
                offered.extend(own.map(|path| FromGame {
                    title: game.title.clone(),
                    path,
                }));
            }
        }
        Ok(Prospect {
            known: self.known_program(recipe)?,
            offered,
            place: root.place,
            sizes: self.sizes(recipe, &[], &root)?,
        })
    }

    /// Where [`Library::install_program`] puts a program asked for at `place`, and the bytes
    /// that it takes. Blocks on the drives.
    pub fn install_sizes(
        &self,
        recipe: &Recipe,
        supplied: &BTreeMap<String, PathBuf>,
        place: Place,
    ) -> Result<(Place, InstallSizes), NotInstalled> {
        let root = self.root_for(recipe, place)?;
        let supplied = self.supplied(recipe, supplied, &root, &Interrupt::new())?;
        Ok((root.place, self.sizes(recipe, &supplied, &root)?))
    }

    fn sizes(
        &self,
        recipe: &Recipe,
        supplied: &[Supplied<'_>],
        root: &Root,
    ) -> Result<InstallSizes, Error> {
        let downloads = recipe.downloads.iter().map(|download| download.size);
        let downloaded = downloads.fold(0, u64::saturating_add);
        let copied: Vec<_> = supplied.iter().flat_map(Supplied::copied).collect();
        let space = import::space(&root.path)?;
        Ok(InstallSizes {
            copied: copied.iter().copied().fold(downloaded, u64::saturating_add),
            room: copied
                .into_iter()
                .map(|size| space.taken_by(size))
                .fold(downloaded, u64::saturating_add)
                .saturating_add(unpack::room(&recipe.downloads))
                .saturating_add(recipe.preparation_space.unwrap_or_default())
                .saturating_add(recipe::FILE_LIMIT + recipe::CONTENT_LIMIT),
        })
    }

    /// What the player supplies for `recipe`, which must have every file that it requires.
    fn supplied<'a>(
        &self,
        recipe: &'a Recipe,
        supplied: &'a BTreeMap<String, PathBuf>,
        root: &Root,
        interrupt: &Interrupt,
    ) -> Result<Vec<Supplied<'a>>, NotInstalled> {
        let storage = fs::metadata(&root.path)?.dev();
        recipe
            .files
            .iter()
            .filter_map(|file| match supplied.get(&file.id) {
                Some(path) if self.has_lost(path) => {
                    Some(Err(NotInstalled::LacksFile(file.id.clone())))
                }
                Some(path) => Some(Supplied::new(file, path, storage, interrupt)),
                None if file.optional => None,
                None => Some(Err(NotInstalled::LacksFile(file.id.clone()))),
            })
            .collect()
    }

    fn assemble(
        &self,
        found: &FoundRecipe,
        supplied: &BTreeMap<String, PathBuf>,
        root: &Root,
        interrupt: &Interrupt,
        progress: &mut dyn FnMut(InstallProgress),
    ) -> Result<Game, NotInstalled> {
        let recipe = &found.recipe;
        self.check_kind(recipe)?;
        self.check_means(recipe)?;
        self.check_supplied(found, supplied)?;
        let supplied = self.supplied(recipe, supplied, root, interrupt)?;
        let sizes = self.sizes(recipe, &supplied, root)?;
        self.make_room(root, sizes.room)?;
        let staging = Staging::create(&root.incoming_dir(), COPY_STAGING)?;
        let content = staging.path().join(CONTENT_DIR);
        let work = staging.path().join("work");
        fs::create_dir(&work)?;
        fs::create_dir(&content)?;
        tree::create(&content, &brought(Layer::Home))?;
        let program = tree::create(&content, &brought(Layer::Program))?;

        // The recipe is checked where nothing changes it any more.
        let own = work.join("recipe");
        if copy_recipe(&found.path, &own)? != found.digest {
            return Err(NotInstalled::Failed(Reason::Damaged));
        }
        let mut archive = recipe::open(&own).map_err(|error| NotInstalled::Failed(error.into()))?;
        // A drive may answer one read otherwise than the next.
        if archive.recipe != *recipe {
            return Err(NotInstalled::Failed(Reason::Damaged));
        }

        let mut copying = Copying {
            interrupt,
            progress,
            copied: 0,
            total: sizes.copied,
        };
        let mut downloads = Vec::new();
        for (index, download) in recipe.downloads.iter().enumerate() {
            let to = work.join(index.to_string());
            fetch(download, &found.parts.downloads[index], &to, &mut copying)?
                .ok_or(NotInstalled::LacksDownload(index))?;
            downloads.push(to);
        }
        for supplied in &supplied {
            self.supply(supplied, &content, &mut copying)?;
        }

        (copying.progress)(InstallProgress::Assembling);
        let mut entries = ENTRIES_LIMIT;
        for (download, file) in recipe.downloads.iter().zip(&downloads) {
            self.bring(download, file, &program, &mut entries, interrupt)?;
        }
        write_own_files(&mut archive, &content, &work)?;
        let cover = write_cover(&mut archive, staging.path())?;
        remove_tree(&work)?;
        if let Some(space) = recipe.preparation_space {
            let Some(preparer) = &self.preparer else {
                return Err(NotInstalled::Failed(Reason::NotInstalled));
            };
            let progress = &mut |thousandths| {
                (copying.progress)(InstallProgress::Preparing(thousandths));
            };
            progress(0);
            preparation::prepare(
                preparer.as_ref(),
                &content.join(hearth_recipe::RECIPE),
                &content,
                space,
                interrupt,
                progress,
            )?;
        }

        self.move_in(recipe, cover, root, staging, interrupt)
    }

    /// Puts a download, the file `file`, in the directory of the program.
    fn bring(
        &self,
        download: &Download,
        file: &Path,
        program: &Path,
        entries: &mut u64,
        interrupt: &Interrupt,
    ) -> Result<(), NotInstalled> {
        let into = tree::create(program, download.into.as_deref().unwrap_or_default())?;
        if let Content::File { name, executable } = &download.content {
            tree::set_file_mode(file, *executable)?;
            let whole = file.with_extension("file");
            fs::create_dir(&whole)?;
            fs::rename(file, whole.join(name))?;
            return Ok(tree::merge(&whole, &into)?);
        }
        let Some(unpacker) = &self.unpacker else {
            return Err(NotInstalled::Failed(Reason::NotInstalled));
        };
        let directory = file.with_extension("unpacked");
        let unpacked = unpack::unpack(
            unpacker.as_ref(),
            file,
            &download.content,
            &directory,
            entries,
            interrupt,
        )?;
        fs::remove_file(file)?;
        Ok(tree::merge(&unpacked, &into)?)
    }

    /// Puts what the player supplies in its place, without a copy where it can be linked.
    fn supply(
        &self,
        supplied: &Supplied<'_>,
        content: &Path,
        copying: &mut Copying<'_>,
    ) -> Result<(), NotInstalled> {
        info!(id = supplied.file.id, path = %supplied.path.display(), "a file of the player's");
        for file in &supplied.files {
            let At::File(from) = &file.found.at else {
                continue;
            };
            let to = match file.path.as_str() {
                "" => supplied.to.clone(),
                path => format!("{}/{path}", supplied.to),
            };
            let (directory, name) = tree::split(&to);
            let to = tree::create(content, directory)?.join(name);
            // Where it cannot be linked, the copy tells what is wrong.
            if !supplied.linked || fs::hard_link(from, &to).is_err() {
                if supplied.linked {
                    copying.total += file.found.size;
                }
                copying
                    .copy(from, &to, file.found.size)
                    .map_err(|failure| {
                        if self.has_lost(from) {
                            NotInstalled::LacksFile(supplied.file.id.clone())
                        } else {
                            failure.into()
                        }
                    })?;
                tree::set_file_mode(&to, false)?;
            }
        }
        Ok(())
    }

    /// Whether `path` was a file of a game that has just been removed from the library.
    fn has_lost(&self, path: &Path) -> bool {
        self.is_ours(path) && !path.exists()
    }

    /// Whether `path` is that of a file of the library, on the console or on a drive.
    fn is_ours(&self, path: &Path) -> bool {
        self.roots().iter().any(|root| path.starts_with(&root.path))
    }

    /// Refuses a recipe that would make an app of a game, or a game of an app, even one that
    /// is no longer installed: its saves and its history stay.
    fn check_kind(&self, recipe: &Recipe) -> Result<(), NotInstalled> {
        let known = self.program_record(&GameId::of_recipe(&recipe.id))?;
        if known.is_some_and(|known| known.kind != recipe.kind) {
            warn!(id = recipe.id, "a recipe changes the type of its program");
            return Err(NotInstalled::Failed(Reason::NotInstalled));
        }
        Ok(())
    }

    /// Refuses what no longer is what its recipe describes, as when another drive took the
    /// place of the one the player chose from.
    fn check_supplied(
        &self,
        found: &FoundRecipe,
        supplied: &BTreeMap<String, PathBuf>,
    ) -> Result<(), NotInstalled> {
        for (file, offered) in found.recipe.files.iter().zip(&found.parts.offered) {
            if let Some(path) = supplied.get(&file.id)
                && !self.is_ours(path)
                && !offered.contains(path)
            {
                return Err(NotInstalled::DriveLacksFile(file.id.clone()));
            }
        }
        Ok(())
    }

    /// Refuses a recipe that needs what this console has no program for.
    fn check_means(&self, recipe: &Recipe) -> Result<(), NotInstalled> {
        let is_packed = |download: &Download| !matches!(download.content, Content::File { .. });
        if recipe.downloads.iter().any(is_packed) && self.unpacker.is_none()
            || recipe.preparation_space.is_some() && self.preparer.is_none()
        {
            warn!(
                id = recipe.id,
                "nothing unpacks or prepares what a recipe brings"
            );
            return Err(NotInstalled::Failed(Reason::NotInstalled));
        }
        Ok(())
    }

    /// Records the program and moves it into the library, in place of the version there.
    fn move_in(
        &self,
        recipe: &Recipe,
        cover: Option<ArtFormat>,
        root: &Root,
        staging: Staging,
        interrupt: &Interrupt,
    ) -> Result<Game, NotInstalled> {
        let id = GameId::of_recipe(&recipe.id);
        let game = Installed {
            size: tree::measure(&staging.path().join(CONTENT_DIR), Unreadable::Fail)?.bytes,
            ..of_recipe(id, recipe, cover, SystemTime::now())
        };
        staging.sync_all()?;
        if interrupt.is_stopped() {
            return Err(NotInstalled::Interrupted(Interruption::Stopped));
        }
        let _commit = lock(&self.commit_lock);
        let known = self.game(&id)?;
        if known.is_some() {
            info!(game = %id, revision = recipe.revision, "a program takes the place of another version");
        }
        if let (Place::Drive(_), Some(art)) = (root.place, cover) {
            staging.move_cover(art, &self.cover_path(&id, art))?;
        }
        let installed = self.put_in_place(&game, None, root, staging, known.as_ref())?;
        if let Place::Drive(_) = root.place {
            self.delete_other_covers(&id, cover);
        }
        Ok(installed)
    }
}

/// The record of the program `recipe` installs.
pub(crate) fn of_recipe(
    id: GameId,
    recipe: &Recipe,
    cover: Option<ArtFormat>,
    added: SystemTime,
) -> Installed<'_> {
    Installed {
        id,
        system: SystemId::Native,
        title: recipe.title.in_language("en"),
        extension: "toml",
        entry: Some(hearth_recipe::RECIPE),
        is_setup: false,
        cover,
        size: 0,
        added,
        disc_files: &[],
        program: Some(ProgramRecord {
            kind: recipe.kind,
            origin: FROM_A_DRIVE.to_owned(),
            revision: recipe.revision,
        }),
    }
}

/// Copies the recipe file `from` to `to`, and returns its SHA-256.
fn copy_recipe(from: &Path, to: &Path) -> Result<[u8; 32], Failure> {
    let copy = || {
        let mut source = File::open(from).map_err(CopyFailure::Read)?;
        let size = source.metadata().map_err(CopyFailure::Read)?.len();
        if size > recipe::FILE_LIMIT {
            return Err(CopyFailure::Damaged);
        }
        let mut target = File::create_new(to).map_err(CopyFailure::Write)?;
        import::copy(
            &mut source,
            &mut target,
            size,
            &Interrupt::new(),
            &mut |_| {},
        )
    };
    copy()
        .map(|copied| copied.sha256)
        .map_err(|failure| failure.at(from))
}

/// Copies to `to` the one of the files `found` that is the download, if one is. Fails when
/// none is and one has its name, or could not be read.
fn fetch(
    download: &Download,
    found: &[PathBuf],
    to: &Path,
    copying: &mut Copying<'_>,
) -> Result<Option<()>, Failure> {
    let before = copying.copied;
    let mut reason = None;
    for from in found {
        copying.copied = before;
        match copying.copy(from, to, download.size) {
            Ok(sha256) if sha256 == download.sha256 => return Ok(Some(())),
            Ok(_) if has_name_of(from, download) => reason = Some(Reason::Damaged),
            Ok(_) => {}
            Err(Failure::Skip(why)) => reason = reason.or(Some(why)),
            Err(failure) => return Err(failure),
        }
        warn!(path = %from.display(), "a file is not the download of its size");
        if let Err(error) = fs::remove_file(to)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error.into());
        }
    }
    reason.map_or(Ok(None), |reason| Err(Failure::Skip(reason)))
}

/// Lays the recipe's own files over what was brought, and keeps the recipe beside them.
fn write_own_files(
    archive: &mut recipe::RecipeFile,
    content: &Path,
    work: &Path,
) -> Result<(), NotInstalled> {
    let unpacked = work.join("own");
    for (index, path) in archive.own_files() {
        let is_program = extract(&mut archive.archive, index, &unpacked)?;
        tree::set_file_mode(&unpacked, is_program)?;
        tree::put(&unpacked, &content.join(brought(path.layer)), &path.path)?;
    }
    fs::write(content.join(hearth_recipe::RECIPE), &archive.text)?;
    Ok(())
}

fn write_cover(
    archive: &mut recipe::RecipeFile,
    directory: &Path,
) -> Result<Option<ArtFormat>, NotInstalled> {
    let Some(name) = &archive.recipe.cover else {
        return Ok(None);
    };
    let (Some(art), Some(index)) = (
        ArtFormat::of_name(name),
        archive.archive.index_for_name(name),
    ) else {
        return Err(NotInstalled::Failed(Reason::Damaged));
    };
    extract(
        &mut archive.archive,
        index,
        &directory.join(art.file_name()),
    )?;
    Ok(Some(art))
}

/// Writes an entry of a recipe file, which was checked, at `to`. Returns whether it is a
/// program.
fn extract(archive: &mut Archive, index: usize, to: &Path) -> Result<bool, NotInstalled> {
    let mut entry = archive
        .by_index(index)
        .map_err(|error| CopyFailure::Package(package::from_zip(error)).at(to))?;
    let mut file = File::create_new(to)?;
    let size = entry.size();
    import::copy(&mut entry, &mut file, size, &Interrupt::new(), &mut |_| {})
        .map_err(|failure| failure.at(to))?;
    Ok(entry.unix_mode().is_some_and(|mode| mode & 0o111 != 0))
}

/// The directory, below `content/`, of what the recipe brings to a layer of its program.
fn brought(layer: Layer) -> String {
    format!("{BROUGHT_DIR}/{}", layer.as_str())
}

/// The recipe of the program `id`, whose directory in the library is `dir`.
fn recipe_in(id: GameId, dir: &Path) -> Option<Recipe> {
    let text = fs::read_to_string(dir.join(CONTENT_DIR).join(hearth_recipe::RECIPE)).ok()?;
    let recipe = Recipe::parse(&text)
        .inspect_err(|error| warn!(%id, %error, "cannot read the recipe of a program"))
        .ok()?;
    (GameId::of_recipe(&recipe.id) == id).then_some(recipe)
}
