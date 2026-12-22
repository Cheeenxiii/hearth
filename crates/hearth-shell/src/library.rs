//! The games the shell shows: the games of `hearth-library` that an
//! installed engine runs, in title order, then by id.
//!
//! The state refers to a game by its index, which never changes while the
//! shell runs: an import adds games after the others. The library lists them
//! in title order, by their row.

use std::cmp::Reverse;
use std::collections::HashMap;

use hearth_games::{ConsoleButtons, Engines, GameId, SystemId};
use hearth_library::Game;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Library {
    games: Vec<Game>,
    /// The index of the game at each row.
    rows: Vec<usize>,
    /// The systems whose games the console runs.
    systems: Vec<SystemId>,
    /// The buttons of each system whose engine places them.
    buttons: HashMap<SystemId, ConsoleButtons>,
}

fn title_order(game: &Game) -> (String, GameId) {
    (game.title.to_lowercase(), game.id)
}

impl Library {
    pub fn new(mut games: Vec<Game>) -> Self {
        games.sort_by_cached_key(title_order);
        let rows = (0..games.len()).collect();
        Self {
            games,
            rows,
            systems: Vec::new(),
            buttons: HashMap::new(),
        }
    }

    /// The games of `games` that an engine of `engines` runs.
    pub fn playable(mut games: Vec<Game>, engines: &Engines) -> Self {
        let systems: Vec<_> = SystemId::ALL
            .into_iter()
            .filter(|&system| engines.for_system(system).is_some())
            .collect();
        games.retain(|game| systems.contains(&game.system));
        let buttons = systems
            .iter()
            .filter_map(|&system| {
                let buttons = engines.for_system(system)?.buttons(system)?;
                Some((system, buttons.clone()))
            })
            .collect();
        Self {
            systems,
            buttons,
            ..Self::new(games)
        }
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

    /// The systems whose games the console runs.
    pub fn systems(&self) -> &[SystemId] {
        &self.systems
    }

    /// The buttons of the console of the game at `index`, if its engine
    /// places them.
    pub fn buttons(&self, index: usize) -> Option<&ConsoleButtons> {
        self.buttons.get(&self.get(index)?.system)
    }

    pub fn position(&self, id: &GameId) -> Option<usize> {
        self.games.iter().position(|game| &game.id == id)
    }

    /// The indexes of the games, in title order.
    pub fn rows(&self) -> &[usize] {
        &self.rows
    }

    /// The row of the game at `index`.
    pub fn row(&self, index: usize) -> Option<usize> {
        self.rows.iter().position(|&game| game == index)
    }

    /// The row that [`Library::add`] would give `game`; none for a game
    /// already listed.
    pub fn row_to_add(&self, game: &Game) -> Option<usize> {
        if self.position(&game.id).is_some() {
            return None;
        }
        let key = title_order(game);
        Some(
            self.rows
                .partition_point(|&listed| title_order(&self.games[listed]) < key),
        )
    }

    /// Lists a new game; its row, returned, moves those after it down.
    pub fn add(&mut self, game: Game) -> Option<usize> {
        let row = self.row_to_add(&game)?;
        self.rows.insert(row, self.games.len());
        self.games.push(game);
        Some(row)
    }

    /// Replaces the record of a game already listed, as the library holds
    /// it after play; its index, returned, and its row do not change.
    pub fn update(&mut self, game: Game) -> Option<usize> {
        let index = self.position(&game.id)?;
        self.games[index] = game;
        Some(index)
    }

    /// Every game, most recent activity first: its last play, or for a
    /// game never played the time it was added. Equal times keep the
    /// library's order.
    pub fn by_activity(&self) -> Vec<usize> {
        let mut games = self.rows.clone();
        games.sort_by_key(|&index| {
            let game = &self.games[index];
            Reverse(game.last_played.unwrap_or(game.added))
        });
        games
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

    /// Game `index`, with another title.
    fn titled(index: usize, title: &str) -> Result<Game, InvalidGameId> {
        Ok(Game {
            title: title.into(),
            ..game(index)?
        })
    }

    #[test]
    fn games_sort_by_title_whatever_the_case() -> Result<(), InvalidGameId> {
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

    /// `len` GBA games of an engine that reads A at the right and B at the
    /// bottom.
    pub(crate) fn library_with_buttons(len: usize) -> Result<Library, Box<dyn std::error::Error>> {
        let engines = tempfile::tempdir()?;
        std::fs::write(
            engines.path().join("hearth-emu.toml"),
            "systems = [\"gba\"]\nexec = [\"/usr/bin/hearth-emu\", \"{content}\"]\n\
             [buttons.gba.original]\na = \"east\"\nb = \"south\"\n",
        )?;
        let games = (0..len).map(game).collect::<Result<_, _>>()?;
        Ok(Library::playable(games, &Engines::load(engines.path())?))
    }

    #[test]
    fn a_game_has_the_buttons_its_engine_places() -> Result<(), Box<dyn std::error::Error>> {
        let placed = library_with_buttons(1)?;
        assert!(placed.buttons(0).is_some());
        assert_eq!(placed.buttons(1), None);
        assert_eq!(library(1)?.buttons(0), None);
        Ok(())
    }

    /// Game `index`, never played, added `seconds` after the epoch.
    fn added(index: usize, seconds: u64) -> Result<Game, InvalidGameId> {
        Ok(Game {
            added: SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
            ..game(index)?
        })
    }

    #[test]
    fn games_come_by_last_play_or_by_date_added_and_updates_keep_positions()
    -> Result<(), InvalidGameId> {
        let mut library = Library::new(vec![
            played(0, 20)?,
            added(1, 10)?,
            played(2, 30)?,
            added(3, 25)?,
        ]);
        assert_eq!(
            library.by_activity(),
            [2, 3, 0, 1],
            "a game never played counts from the time it was added"
        );
        assert_eq!(library.update(played(1, 40)?), Some(1));
        assert_eq!(library.get(1), Some(&played(1, 40)?));
        assert_eq!(library.by_activity(), [1, 2, 3, 0]);
        Ok(())
    }

    #[test]
    fn a_game_added_takes_its_row_and_leaves_the_indexes() -> Result<(), InvalidGameId> {
        let mut library = Library::new(vec![titled(0, "Advance Wars")?, titled(1, "Zelda")?]);
        let new = titled(2, "metroid")?;
        assert_eq!(library.row_to_add(&new), Some(1));
        assert_eq!(library.add(new.clone()), Some(1));
        assert_eq!(library.rows(), [0, 2, 1]);
        assert_eq!(
            (library.row(1), library.position(&new.id)),
            (Some(2), Some(2))
        );
        assert_eq!(library.add(new), None, "listed once");
        assert_eq!(library.len(), 3);
        assert_eq!(library.by_activity(), [0, 2, 1], "equal times: by title");
        Ok(())
    }

    #[test]
    fn games_with_the_same_activity_keep_title_order() -> Result<(), InvalidGameId> {
        assert_eq!(library(3)?.by_activity(), [0, 1, 2]);

        let games = [titled(1, "METROID")?, titled(2, "Metroid")?];
        let mut reversed = games.clone();
        reversed.reverse();
        for listed in [games.clone(), reversed] {
            let library = Library::new(listed.into());
            assert_eq!(library.by_activity(), [0, 1]);
            assert_eq!(
                [library.get(0), library.get(1)],
                [Some(&games[0]), Some(&games[1])],
                "titles that differ only in case go by id, however listed"
            );
        }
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
