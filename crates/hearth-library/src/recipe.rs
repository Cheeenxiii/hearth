//! Reading `.hearth-recipe` files: ZIP archives that hold a recipe, its cover and a few
//! files of its own (`protocols/recipe.md`).

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::Path;

use hearth_games::is_storable;
use hearth_recipe::{Layer, LayerPath, RECIPE, Recipe, RecipeError};
use sha2::{Digest, Sha256};

use crate::cover::{ArtFormat, COVER_LIMIT};
use crate::files::go_together;
use crate::package::{self, Archive, PackageError};

/// Extension of the files that hold a recipe.
pub const RECIPE_EXTENSION: &str = "hearth-recipe";

/// Largest recipe file, in bytes, and largest total of what it holds.
pub(crate) const FILE_LIMIT: u64 = 16 * 1024 * 1024;
pub(crate) const CONTENT_LIMIT: u64 = 64 * 1024 * 1024;

/// Largest `recipe.toml` read, in bytes.
const TEXT_LIMIT: u64 = 256 * 1024;

/// Why a recipe file is refused. The sentences are for its author.
#[derive(Debug, thiserror::Error)]
pub enum RecipeFileError {
    #[error("cannot be read: {0}")]
    Io(#[from] io::Error),
    #[error("is not an archive that Hearth reads, or is damaged")]
    Archive,
    #[error("the drive cannot be read")]
    Unreadable,
    #[error("{0}")]
    Recipe(#[from] RecipeError),
    #[error("{0}")]
    Content(String),
}

impl From<PackageError> for RecipeFileError {
    fn from(error: PackageError) -> Self {
        match error {
            PackageError::Unreadable => Self::Unreadable,
            _ => Self::Archive,
        }
    }
}

fn refuse<T>(message: impl Into<String>) -> Result<T, RecipeFileError> {
    Err(RecipeFileError::Content(message.into()))
}

/// A recipe file, open.
pub(crate) struct RecipeFile {
    pub recipe: Recipe,
    /// Its `recipe.toml`.
    pub text: String,
    pub archive: Archive,
}

impl RecipeFile {
    /// The files that go over the program: the place of each in the archive, and where it
    /// goes.
    pub(crate) fn own_files(&self) -> Vec<(usize, LayerPath)> {
        (0..self.archive.len())
            .filter_map(|index| {
                let name = self.archive.name_for_index(index)?.ok()?;
                Some((index, layer_file(&name)?))
            })
            .collect()
    }
}

/// Reads the recipe in the file at `path`, and checks what the file holds beside it.
pub fn read_recipe(path: &Path) -> Result<Recipe, RecipeFileError> {
    Ok(open(path)?.recipe)
}

/// The recipe in the file at `path`, and the SHA-256 of the whole file.
pub(crate) fn read_with_digest(path: &Path) -> Result<(Recipe, [u8; 32]), RecipeFileError> {
    let recipe = read_recipe(path)?;
    let mut whole = Vec::new();
    File::open(path)?.take(FILE_LIMIT).read_to_end(&mut whole)?;
    Ok((recipe, Sha256::digest(whole).into()))
}

/// The cover in the recipe file at `path`, whose recipe was read before.
pub(crate) fn read_cover(path: &Path) -> Result<Option<Vec<u8>>, RecipeFileError> {
    let mut file = open(path)?;
    let cover = file.recipe.cover.as_ref();
    cover
        .map(|cover| read_entry(&mut file.archive, cover, COVER_LIMIT))
        .transpose()
}

pub(crate) fn open(path: &Path) -> Result<RecipeFile, RecipeFileError> {
    if fs::metadata(path)?.len() > FILE_LIMIT {
        return refuse("the file is over 16 MiB");
    }
    let mut archive = package::open(path)?;
    let text = read_entry(&mut archive, RECIPE, TEXT_LIMIT)?;
    let text = String::from_utf8(text)
        .map_err(|_| RecipeFileError::Content(format!("{RECIPE} is not UTF-8")))?;
    let recipe = Recipe::parse(&text)?;
    check_entries(&mut archive, &recipe)?;
    if let Some(cover) = &recipe.cover {
        let format = ArtFormat::of_name(cover);
        let image = read_entry(&mut archive, cover, COVER_LIMIT)?;
        if !format.is_some_and(|format| format.accepts(&image)) {
            return refuse("the cover is not a still PNG or JPEG image of at most 4,096 pixels");
        }
    }
    Ok(RecipeFile {
        recipe,
        text,
        archive,
    })
}

fn read_entry(archive: &mut Archive, name: &str, limit: u64) -> Result<Vec<u8>, RecipeFileError> {
    let Some(index) = archive.index_for_name(name) else {
        return refuse(format!("{name} is missing"));
    };
    let entry = archive.by_index(index).map_err(package::from_zip)?;
    if entry.size() > limit {
        return refuse(format!("{name} is over {limit} bytes"));
    }
    let mut bytes = Vec::new();
    entry
        .take(limit)
        .read_to_end(&mut bytes)
        .map_err(package::from_io)?;
    Ok(bytes)
}

/// Checks that every entry is a whole file with a use in the recipe, and that the console can
/// keep them together. Each is unpacked: the size an archive declares may be another.
fn check_entries(archive: &mut Archive, recipe: &Recipe) -> Result<(), RecipeFileError> {
    let mut left = CONTENT_LIMIT;
    let mut paths = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(package::from_zip)?;
        let name = entry.name().map_err(package::from_zip)?.into_owned();
        if !is_storable(&name) || package::check_readable(&entry).is_err() {
            return refuse(format!("{name:?} is not a plain file with a plain path"));
        }
        match layer_file(&name) {
            Some(path) if recipe.meets_shared(&path) => {
                return refuse(format!("{name:?} is in the way of shared.place"));
            }
            Some(_) => {}
            None if name == RECIPE || recipe.cover.as_ref() == Some(&name) => {}
            None => return refuse(format!("{name:?} has no use in a recipe")),
        }
        let read = io::copy(&mut (&mut entry).take(left + 1), &mut io::sink());
        left = match left.checked_sub(read.map_err(package::from_io)?) {
            Some(left) => left,
            None => return refuse("the files are over 64 MiB in all"),
        };
        paths.push(name);
    }
    if !go_together(paths.iter().map(String::as_str)) {
        return refuse("a file has the path of another, but for its case, or is below it");
    }
    Ok(())
}

/// Where a file of the recipe goes over the program, by its name in the archive.
fn layer_file(name: &str) -> Option<LayerPath> {
    let (directory, path) = name.split_once('/')?;
    let layer = [Layer::Program, Layer::Home]
        .into_iter()
        .find(|layer| layer.as_str() == directory)?;
    Some(LayerPath {
        layer,
        path: path.to_owned(),
    })
}
