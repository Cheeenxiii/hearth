//! What the engines keep in their caches for one game and one player, in
//! `<engine>/programs/<game id>/<profile id>` (`protocols/engine-manifest.md`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use hearth_games::{GameId, ProfileId};

use crate::library::{Library, Result, lock, remove_tree};

/// The directory of an engine's cache whose content belongs to one game and one player.
const PROGRAMS_DIR: &str = "programs";

impl Library {
    /// Deletes what the engines, whose caches are in `engines`, keep for a game that is not
    /// in the library or for a profile that it does not have. No game can be installed
    /// meanwhile, since one that comes back has the id it had. After a failure, the first of
    /// which is returned, the rest is deleted all the same.
    pub fn clear_caches(&self, engines: &Path) -> Result<()> {
        let _commit = lock(&self.commit_lock);
        for_each(entries(engines)?, |engine| {
            for_each(entries(&engine.join(PROGRAMS_DIR))?, |game| {
                self.clear_game(game)
            })
        })
    }

    fn clear_game(&self, game: &Path) -> Result<()> {
        let id = named::<GameId>(game);
        if !id.map_or(Ok(false), |id| self.is_in_library(&id))? {
            return remove(game);
        }
        let players = entries(game)?;
        // Read after the directories: a new profile has one of its own only later.
        let profiles = self.profiles()?;
        for_each(players, |player| {
            let id = named::<ProfileId>(player);
            if profiles.iter().any(|profile| Some(profile.id) == id) {
                return Ok(());
            }
            remove(player)
        })
    }
}

/// Does `work` for every one of `paths`, and returns the first failure.
fn for_each(paths: Vec<PathBuf>, work: impl Fn(&Path) -> Result<()>) -> Result<()> {
    let mut done = Ok(());
    for path in paths {
        done = done.and(work(&path));
    }
    done
}

/// What is in `dir`; nothing when it is missing or is not a directory. An engine writes its
/// cache: a link there may lead out of it, and is not followed.
fn entries(dir: &Path) -> Result<Vec<PathBuf>> {
    if !is_directory(dir)? {
        return Ok(Vec::new());
    }
    let entries = fs::read_dir(dir)?.map(|entry| entry.map(|entry| entry.path()));
    Ok(entries.collect::<io::Result<_>>()?)
}

fn is_directory(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(metadata.is_dir()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn remove(path: &Path) -> Result<()> {
    if is_directory(path)? {
        remove_tree(path)?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(())
}

fn named<T: FromStr>(path: &Path) -> Option<T> {
    path.file_name()?.to_str()?.parse().ok()
}
