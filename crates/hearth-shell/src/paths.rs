//! Where the shell finds engines and games and keeps saves.

use std::path::{Path, PathBuf};

use hearth_games::GameId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// Engine manifests (`protocols/engine-manifest.md`).
    pub engines: PathBuf,
    /// Game files offered on the home screen (M1: one flat folder).
    pub games: PathBuf,
    /// One directory of cartridge saves per game id.
    pub saves: PathBuf,
}

impl Paths {
    /// Paths of an installed system: engines from the image, player data
    /// under `data`, normally `/var/lib/hearth`.
    pub fn new(engines: PathBuf, data: &Path) -> Self {
        Self {
            engines,
            games: data.join("games"),
            saves: data.join("saves"),
        }
    }

    pub fn save_dir(&self, game: &GameId) -> PathBuf {
        self.saves.join(game.to_string())
    }
}
