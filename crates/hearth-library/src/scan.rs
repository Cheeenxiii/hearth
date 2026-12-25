//! What a drive has for the console: its games, found as [`hearth_game_files`] describes, and
//! its recipes. A game whose file name and size match the source of one installed earlier is
//! marked as already on the console (a heuristic: the copy decides by game id).

use std::collections::HashSet;
use std::path::PathBuf;

use hearth_games::SystemId;
use tracing::warn;

pub use hearth_game_files::scan::{Candidate, FileName};
pub(crate) use hearth_game_files::scan::{MAX_DEPTH, Source};
use hearth_game_files::scan::{Refused, Search};

use crate::interrupt::{Interrupt, REMOVAL_REPORTED_WITHIN};
use crate::library::{Library, Result};
use crate::package::PackageError;
use crate::programs::{self, FoundRecipe};
use crate::recipe::{self, RECIPE_EXTENSION};

/// Most recipes taken from a drive.
const RECIPES_LIMIT: usize = 500;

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
    /// "Can't be installed here": its installer fails, or needs an answer; or what a recipe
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
}

impl From<Refused> for NotImported {
    fn from(refused: Refused) -> Self {
        Self {
            file: refused.file,
            reason: refused.reason.into(),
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
        checked: impl FnMut(u64),
    ) -> Result<Option<DriveContents>> {
        let search = Search {
            folders: mounts,
            depth: MAX_DEPTH,
            may_be_games: false,
            systems,
            installers: self.installers.is_some(),
            listed: systems
                .contains(&SystemId::Native)
                .then_some(RECIPE_EXTENSION),
            disc_reader: &self.disc_reader,
        };
        let Some(mut found) = search.run(interrupt, checked)? else {
            return Ok(None);
        };

        let mut contents = DriveContents::default();
        let mut read = Vec::new();
        for path in std::mem::take(&mut found.listed) {
            if interrupt.get().is_some() {
                return Ok(None);
            }
            if read.len() == RECIPES_LIMIT {
                warn!("the drive has too many recipes: the others are left out");
                break;
            }
            match recipe::read_recipe(&path) {
                Ok(recipe) if recipe.claim_to_be_hearths().is_some() => {
                    contents.refused.push(NotImported {
                        file: FileName::of(&path),
                        reason: Reason::NotRecognised,
                    });
                }
                Ok(recipe) => read.push((path, recipe)),
                Err(error) => {
                    warn!(path = %path.display(), %error, "cannot take a recipe");
                    let reason = Reason::from(error);
                    found.unread |= reason == Reason::Unreadable;
                    contents.refused.push(NotImported {
                        file: FileName::of(&path),
                        reason,
                    });
                }
            }
        }
        let recipes: Vec<_> = read.iter().map(|(_, recipe)| recipe).collect();
        let Some(parts) = programs::find_parts(&recipes, mounts, interrupt) else {
            return Ok(None);
        };
        contents.recipes = read
            .into_iter()
            .zip(parts)
            .map(|((path, recipe), parts)| FoundRecipe {
                path,
                recipe,
                parts,
            })
            .collect();
        let brought: HashSet<_> = contents
            .recipes
            .iter()
            .flat_map(FoundRecipe::brought)
            .collect();
        found
            .examined
            .retain(|found| !brought.contains(found.path.as_path()));

        // The last file may have ended early.
        if interrupt.get().is_some() {
            return Ok(None);
        }
        // What could not be read may be the start of a removal.
        if found.unread && interrupt.wait(REMOVAL_REPORTED_WITHIN).is_some() {
            return Ok(None);
        }

        let (games, refused) = found.into_games();
        contents.games = games;
        contents
            .refused
            .extend(refused.into_iter().map(NotImported::from));
        for game in &mut contents.games {
            let (name, size) = game.source_key();
            game.already_on_console = self.has_source(&name, size)?;
        }
        contents.games.sort_by_key(|game| game.already_on_console);
        contents
            .recipes
            .sort_by_cached_key(|found| found.recipe.title.in_language("en").to_lowercase());
        Ok(Some(contents))
    }
}
