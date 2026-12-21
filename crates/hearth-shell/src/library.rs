//! The games the shell shows: the games of `hearth-library` that an
//! installed engine runs, in title order.
//!
//! The state refers to a game by its position here. Positions stay valid
//! while the shell runs: the set of games only changes with an import,
//! which the shell does not offer yet.

use std::cmp::Reverse;

use hearth_games::{Engines, GameId};
use hearth_library::Game;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Library {
    games: Vec<Game>,
}

impl Library {
    pub fn new(mut games: Vec<Game>) -> Self {
        games.sort_by_cached_key(|game| game.title.to_lowercase());
        Self { games }
    }

    /// The games of `games` that an engine of `engines` runs.
    pub fn playable(mut games: Vec<Game>, engines: &Engines) -> Self {
        games.retain(|game| engines.for_system(game.system).is_some());
        Self::new(games)
    }

    pub fn len(&self) -> usize {
        self.games.len()
    }

    pub fn is_empty(&self) -> bool {
        self.games.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&Game> {
        self.games.get(index)
    }

    pub fn position(&self, id: &GameId) -> Option<usize> {
        self.games.iter().position(|game| &game.id == id)
    }

    /// Replaces the record of a game already listed, as the library holds
    /// it after a session; its position does not change.
    pub fn update(&mut self, game: Game) {
        if let Some(index) = self.position(&game.id) {
            self.games[index] = game;
        }
    }

    /// The games played at least once, most recently played first.
    pub fn by_last_play(&self) -> Vec<usize> {
        let mut played: Vec<usize> = (0..self.games.len())
            .filter(|&index| self.games[index].last_played.is_some())
            .collect();
        played.sort_by_key(|&index| Reverse(self.games[index].last_played));
        played
    }
}

/// The hue, in degrees, of a game's key colour: its tile while it has no
/// art. Stable for a game, whatever its title.
pub fn key_hue(id: &GameId) -> u16 {
    let [high, low, ..] = *id.as_bytes();
    u16::from_be_bytes([high, low]) % 360
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    use hearth_games::{InvalidGameId, SystemId};

    use super::*;

    /// A GBA game titled and identified by `index`, never played.
    pub(crate) fn game(index: usize) -> Result<Game, InvalidGameId> {
        Ok(Game {
            id: format!("{index:064x}").parse()?,
            system: SystemId::Gba,
            title: format!("{index:04}"),
            content: PathBuf::from(format!("/library/games/{index:04}/game.gba")),
            cover: None,
            size: 0,
            added: SystemTime::UNIX_EPOCH,
            favourite: false,
            play_time: Duration::ZERO,
            last_played: None,
        })
    }

    /// A library of `len` games, titled and identified by their index.
    pub(crate) fn library(len: usize) -> Result<Library, InvalidGameId> {
        Ok(Library::new((0..len).map(game).collect::<Result<_, _>>()?))
    }

    /// When game `index` was last played, `seconds` after the epoch.
    pub(crate) fn played(index: usize, seconds: u64) -> Result<Game, InvalidGameId> {
        Ok(Game {
            last_played: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)),
            ..game(index)?
        })
    }

    #[test]
    fn games_sort_by_title_whatever_the_case() -> Result<(), InvalidGameId> {
        let titled = |index, title: &str| -> Result<Game, InvalidGameId> {
            Ok(Game {
                title: title.into(),
                ..game(index)?
            })
        };
        let library = Library::new(vec![
            titled(0, "zelda")?,
            titled(1, "Advance Wars")?,
            titled(2, "Metroid")?,
        ]);
        let titles: Vec<_> = (0..library.len())
            .filter_map(|index| library.get(index))
            .map(|game| game.title.as_str())
            .collect();
        assert_eq!(titles, ["Advance Wars", "Metroid", "zelda"]);
        Ok(())
    }

    #[test]
    fn only_games_an_engine_runs_are_shown() -> Result<(), Box<dyn std::error::Error>> {
        let engines = tempfile::tempdir()?;
        std::fs::write(
            engines.path().join("hearth-emu.toml"),
            "systems = [\"gba\"]\nexec = [\"/usr/bin/hearth-emu\", \"{content}\"]\n",
        )?;
        let nes = Game {
            system: SystemId::Nes,
            ..game(1)?
        };
        let library = Library::playable(vec![game(0)?, nes], &Engines::load(engines.path())?);
        assert_eq!(library.len(), 1);
        assert_eq!(library.position(&game(0)?.id), Some(0));
        Ok(())
    }

    #[test]
    fn played_games_come_most_recent_first_and_updates_keep_positions() -> Result<(), InvalidGameId>
    {
        let mut library = Library::new(vec![played(0, 20)?, game(1)?, played(2, 30)?]);
        assert_eq!(library.by_last_play(), [2, 0]);
        library.update(played(1, 40)?);
        assert_eq!(library.get(1), Some(&played(1, 40)?));
        assert_eq!(library.by_last_play(), [1, 2, 0]);
        Ok(())
    }

    #[test]
    fn the_key_hue_comes_from_the_game_id() -> Result<(), InvalidGameId> {
        assert_eq!(key_hue(&"0".repeat(64).parse()?), 0);
        let id = format!("0169{}", "f".repeat(60));
        assert_eq!(key_hue(&id.parse()?), 0x0169 % 360);
        Ok(())
    }
}
