//! The saves that others replaced, each in a directory with a number, the last one the
//! highest:
//!
//! ```text
//! <data>/history/<profile id>/<game id>/<number>/save/          the whole save directory
//! <data>/history/<profile id>/<game id>/<number>/replaced.json  what it was
//! ```

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use hearth_games::{GameId, ProfileId};
use serde::{Deserialize, Serialize};
use tracing::{error, warn};

use super::content::SaveState;
use super::replacement::Cause;
use super::{delete_dir, directory_name, entries};
use crate::library::{Library, Result, sync_dir, unix_seconds};

pub(super) const REPLACED: &str = "replaced.json";
pub(super) const SAVE: &str = "save";

/// How many saves the history keeps of a game, for a profile.
const LENGTH: usize = 10;

/// What a save of the history was, and why another took its place.
#[derive(Serialize, Deserialize)]
pub(super) struct Replaced {
    by: String,
    session: String,
    /// The games whose saves were replaced in the same step, this one included.
    pub games: Vec<String>,
    /// When, by the clock of the console.
    replaced: i64,
    /// That of the content; `None` when there was no save.
    pub digest: Option<String>,
}

impl Replaced {
    pub(super) fn new(cause: &Cause, games: &[GameId], save: Option<&SaveState>) -> Self {
        Self {
            by: cause.by.clone(),
            session: cause.session.clone(),
            games: games.iter().map(GameId::to_string).collect(),
            replaced: unix_seconds(SystemTime::now()),
            digest: save.map(|save| save.digest.clone()),
        }
    }

    /// That of the entry `dir`; `None` for one that cannot be read.
    pub(super) fn read(dir: &Path) -> Option<Self> {
        let text = fs::read(dir.join(REPLACED));
        let read = text.and_then(|text| Ok(serde_json::from_slice(&text)?));
        read.inspect_err(|error| {
            warn!(path = %dir.display(), %error, "a replaced save says not what it is");
        })
        .ok()
    }

    /// Writes it durably in the entry `dir`.
    pub(super) fn write(&self, dir: &Path) -> io::Result<()> {
        let partial = dir.join(format!("{REPLACED}.partial"));
        let mut file = fs::File::create(&partial)?;
        file.write_all(&serde_json::to_vec(self)?)?;
        file.sync_all()?;
        fs::rename(partial, dir.join(REPLACED))?;
        sync_dir(dir)
    }
}

impl Library {
    /// The directory of the history of a game, created durably.
    pub(super) fn create_history_dir(
        &self,
        profile: &ProfileId,
        game: &GameId,
    ) -> io::Result<PathBuf> {
        let history = self.history_dir(profile, game);
        fs::create_dir_all(&history)?;
        for dir in history.ancestors().skip(1).take(3) {
            sync_dir(dir)?;
        }
        Ok(history)
    }

    /// Moves `entry`, whole and durable, to the history of a game in one step. Then deletes
    /// the older ones that hold the same save and were replaced alone, and those beyond its
    /// length. The caller holds `saves_lock`.
    pub(super) fn enter_history(
        &self,
        profile: &ProfileId,
        game: &GameId,
        entry: &Path,
    ) -> io::Result<()> {
        let history = self.create_history_dir(profile, game)?;
        let earlier = numbered(&history)?;
        let number = earlier.last().map_or(1, |last| last + 1);
        let entered = history.join(number.to_string());
        fs::rename(entry, &entered)?;
        sync_dir(&history)?;
        if let Err(error) = self.shorten(profile, game, &earlier, &entered) {
            warn!(%profile, %game, %error, "an older save stays in the history");
        }
        Ok(())
    }

    /// Deletes the history of the profiles that a version of Hearth that knows nothing of it
    /// removed: they have neither a row nor saves.
    pub(crate) fn delete_unowned_history(&self) -> Result<()> {
        let profiles = self.profiles()?;
        let histories = entries(&self.history).unwrap_or_else(|error| {
            error!(%error, "cannot list the earlier saves");
            Vec::new()
        });
        for entry in histories {
            let Some(id) = directory_name::<ProfileId>(&entry) else {
                continue;
            };
            let is_removed = profiles.iter().all(|profile| profile.id != id)
                && matches!(self.profile_saves_dir(&id).try_exists(), Ok(false));
            if is_removed && let Err(error) = delete_dir(&entry.path()) {
                error!(profile = %id, %error, "cannot delete the history of a removed profile");
            }
        }
        Ok(())
    }

    fn shorten(
        &self,
        profile: &ProfileId,
        game: &GameId,
        earlier: &[u64],
        entered: &Path,
    ) -> io::Result<()> {
        let history = self.history_dir(profile, game);
        let digest = Replaced::read(entered).and_then(|entered| entered.digest);
        let mut length = 1;
        for number in earlier.iter().rev() {
            let name = number.to_string();
            let replaced = Replaced::read(&history.join(&name));
            let is_same = digest.is_some()
                && replaced
                    .is_some_and(|replaced| replaced.games.len() == 1 && replaced.digest == digest);
            if !is_same {
                length += 1;
            }
            if is_same || length > LENGTH {
                let removed_name = format!("{profile}-{game}-{name}");
                if let Some(removed) = self.set_aside(&history, &name, &removed_name)? {
                    removed.delete()?;
                }
            }
        }
        Ok(())
    }
}

/// The numbers of the entries of `history`, the oldest first.
fn numbered(history: &Path) -> io::Result<Vec<u64>> {
    let mut numbers: Vec<u64> = entries(history)?
        .iter()
        .filter_map(directory_name)
        .collect();
    numbers.sort_unstable();
    Ok(numbers)
}
