//! The games the shell shows: the games of `hearth-library` that an
//! installed engine runs, in title order, then by id, and the history the
//! current profile has of them.
//!
//! The state refers to a game by its index, which never changes while the
//! shell runs: an import adds games after the others, and a game removed keeps
//! its index without being listed. The library lists them in title order, by
//! their row.

use std::cmp::Reverse;
use std::collections::HashMap;

use hearth_games::{ConsoleButtons, Engines, GameId, SystemId};
use hearth_library::{Game, Place, Play};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Library {
    /// Those removed since the shell started included.
    games: Vec<Game>,
    /// The index of the game at each row.
    rows: Vec<usize>,
    /// The systems whose games the console runs.
    systems: Vec<SystemId>,
    /// Those that this machine lacks something for.
    beyond: Vec<SystemId>,
    /// What the current profile did with each game it played or marked,
    /// listed or not: a game added later has its history here.
    history: HashMap<GameId, Play>,
    /// The buttons of each system whose engine places them.
    buttons: HashMap<SystemId, ConsoleButtons>,
}

fn title_order(game: &Game) -> (String, GameId) {
    (game.title.to_lowercase(), game.id)
}

impl Library {
    /// `games`, and the current profile's `history` of them.
    pub fn new(mut games: Vec<Game>, history: HashMap<GameId, Play>) -> Self {
        games.sort_by_cached_key(title_order);
        let rows = (0..games.len()).collect();
        Self {
            games,
            rows,
            systems: Vec::new(),
            beyond: Vec::new(),
            history,
            buttons: HashMap::new(),
        }
    }

    /// The games of `games` that an engine of `engines` runs.
    pub fn playable(
        mut games: Vec<Game>,
        history: HashMap<GameId, Play>,
        engines: &Engines,
    ) -> Self {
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
            ..Self::new(games, history)
        }
    }

    /// How many games are listed.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&Game> {
        self.games.get(index)
    }

    /// The systems whose games the console runs.
    pub fn systems(&self) -> &[SystemId] {
        &self.systems
    }

    /// Which systems this machine lacks something for.
    pub fn set_beyond(&mut self, systems: Vec<SystemId>) {
        self.beyond = systems;
    }

    pub fn beyond(&self) -> &[SystemId] {
        &self.beyond
    }

    /// Whether this machine runs the games of `system`, as far as is known.
    pub fn runs(&self, system: SystemId) -> bool {
        !self.beyond.contains(&system)
    }

    /// The current profile's history of the game at `index`.
    pub fn play(&self, index: usize) -> Play {
        self.get(index)
            .and_then(|game| self.history.get(&game.id))
            .copied()
            .unwrap_or_default()
    }

    /// The buttons of the console of the game at `index`, if its engine
    /// places them.
    pub fn buttons(&self, index: usize) -> Option<&ConsoleButtons> {
        self.buttons.get(&self.get(index)?.system)
    }

    /// The index of a game that is listed.
    pub fn position(&self, id: &GameId) -> Option<usize> {
        self.rows
            .iter()
            .copied()
            .find(|&index| self.games[index].id == *id)
    }

    /// The indexes of the games, in title order.
    pub fn rows(&self) -> &[usize] {
        &self.rows
    }

    /// The row of the game at `index`.
    fn row(&self, index: usize) -> Option<usize> {
        self.rows.iter().position(|&game| game == index)
    }

    /// Updates a game already listed, which keeps its title: a set of discs
    /// that completes a game changes its files. Returns the game's index if it
    /// is listed.
    pub fn update(&mut self, game: &Game) -> Option<usize> {
        let index = self.position(&game.id)?;
        self.games[index].clone_from(game);
        Some(index)
    }

    /// Whether the console does not keep up with a game from now on.
    pub fn set_slow(&mut self, id: &GameId, slow: bool) {
        if let Some(index) = self.position(id) {
            self.games[index].slow = slow;
        }
    }

    /// Lists a game that is not; its row, returned, moves those after it down.
    pub fn add(&mut self, game: Game) -> Option<usize> {
        if self.position(&game.id).is_some() {
            return None;
        }
        let key = title_order(&game);
        let row = self
            .rows
            .partition_point(|&listed| title_order(&self.games[listed]) < key);
        let removed = self.games.iter().position(|known| known.id == game.id);
        let index = match removed {
            Some(index) => {
                self.games[index] = game;
                index
            }
            None => {
                self.games.push(game);
                self.games.len() - 1
            }
        };
        self.rows.insert(row, index);
        Some(row)
    }

    /// The drive of `place` went: its games stay, without their files.
    pub fn put_out_of_reach(&mut self, place: Place) {
        for game in self.games.iter_mut().filter(|game| game.place == place) {
            game.files = None;
        }
    }

    /// Stops listing the game at `index`; returns its id and the row it had.
    pub fn remove(&mut self, index: usize) -> Option<(GameId, usize)> {
        let row = self.row(index)?;
        self.rows.remove(row);
        Some((self.games[index].id, row))
    }

    /// Replaces the profile's history of a game; returns the game's index if
    /// it is listed.
    pub fn set_play(&mut self, id: GameId, play: Play) -> Option<usize> {
        self.history.insert(id, play);
        self.position(&id)
    }

    /// Replaces the history of every game by that of another profile.
    pub fn set_history(&mut self, history: HashMap<GameId, Play>) {
        self.history = history;
    }

    /// The apps, the last opened first, then those the profile never opened.
    /// Equal times keep the library's order.
    pub fn apps_by_opening(&self) -> Vec<usize> {
        let mut apps = self.rows.clone();
        apps.retain(|&index| self.games[index].is_app());
        apps.sort_by_key(|&index| Reverse(self.play(index).last_played));
        apps
    }

    /// Every game, most recent activity first: its last play or the
    /// time it was added, whichever is later. Equal times keep the library's
    /// order.
    pub fn by_activity(&self) -> Vec<usize> {
        let mut games = self.rows.clone();
        games.sort_by_key(|&index| {
            Reverse(
                self.play(index)
                    .last_played
                    .max(Some(self.games[index].added)),
            )
        });
        games
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    use hearth_games::{InvalidGameId, SystemId};
    use hearth_library::GameFiles;

    use super::*;

    /// A GBA game titled and identified by `index`.
    pub(crate) fn game(index: usize) -> Result<Game, InvalidGameId> {
        Ok(Game {
            id: format!("{index:064x}").parse()?,
            system: SystemId::Gba,
            title: format!("{index:04}"),
            place: Place::Console,
            files: Some(GameFiles {
                content: PathBuf::from(format!("/library/games/{index:04}/game.gba")),
                content_dir: None,
            }),
            installed: false,
            program: None,
            cover: None,
            size: 0,
            added: SystemTime::UNIX_EPOCH,
            slow: false,
        })
    }

    /// A library of `len` games never played, titled and identified by their
    /// index.
    pub(crate) fn library(len: usize) -> Result<Library, InvalidGameId> {
        Ok(Library::new(
            (0..len).map(game).collect::<Result<_, _>>()?,
            HashMap::new(),
        ))
    }

    /// A library of `len` apps, all from recipes.
    pub(crate) fn library_of_apps(len: usize) -> Result<Library, InvalidGameId> {
        let mut apps = (0..len).map(game).collect::<Result<Vec<_>, _>>()?;
        for app in &mut apps {
            app.program = Some(hearth_recipe::Kind::App);
        }
        Ok(Library::new(apps, HashMap::new()))
    }

    /// Windows game `index`, a folder of files.
    pub(crate) fn windows_game(index: usize) -> Result<Game, InvalidGameId> {
        Ok(Game {
            system: SystemId::Pc,
            ..game(index)?
        })
    }

    /// A library of `len` of them.
    pub(crate) fn library_for_windows(len: usize) -> Result<Library, InvalidGameId> {
        let games = (0..len).map(windows_game).collect::<Result<_, _>>()?;
        Ok(Library::new(games, HashMap::new()))
    }

    /// The history of a game last played `seconds` after the epoch.
    pub(crate) fn played(seconds: u64) -> Play {
        Play {
            last_played: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)),
            ..Play::default()
        }
    }

    /// Game `index`, added `seconds` after the epoch.
    pub(crate) fn added(index: usize, seconds: u64) -> Result<Game, InvalidGameId> {
        Ok(Game {
            added: SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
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
        let library = Library::new(
            vec![
                titled(0, "zelda")?,
                titled(1, "Advance Wars")?,
                titled(2, "Metroid")?,
            ],
            HashMap::new(),
        );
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
        let library = Library::playable(
            vec![game(0)?, nes],
            HashMap::new(),
            &Engines::load(engines.path())?,
        );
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
        Ok(Library::playable(
            games,
            HashMap::new(),
            &Engines::load(engines.path())?,
        ))
    }

    #[test]
    fn a_game_has_the_buttons_its_engine_places() -> Result<(), Box<dyn std::error::Error>> {
        let placed = library_with_buttons(1)?;
        assert!(placed.buttons(0).is_some());
        assert_eq!(placed.buttons(1), None);
        assert_eq!(library(1)?.buttons(0), None);
        Ok(())
    }

    #[test]
    fn games_come_by_last_play_or_by_date_added_and_play_keeps_positions()
    -> Result<(), InvalidGameId> {
        let mut library = Library::new(
            vec![game(0)?, added(1, 10)?, game(2)?, added(3, 25)?],
            HashMap::from([(game(0)?.id, played(20)), (game(2)?.id, played(30))]),
        );
        assert_eq!(
            library.by_activity(),
            [2, 3, 0, 1],
            "a game never played counts from the time it was added"
        );
        assert_eq!(library.set_play(game(3)?.id, played(0)), Some(3));
        assert_eq!(library.by_activity(), [2, 3, 0, 1], "imported again");
        assert_eq!(library.set_play(game(1)?.id, played(40)), Some(1));
        assert_eq!(library.play(1), played(40));
        assert_eq!(library.get(1), Some(&added(1, 10)?));
        assert_eq!(library.by_activity(), [1, 2, 3, 0]);
        Ok(())
    }

    #[test]
    fn a_game_removed_keeps_its_index_for_its_return() -> Result<(), InvalidGameId> {
        let mut library = Library::new(
            vec![titled(0, "Advance Wars")?, titled(1, "Zelda")?],
            HashMap::new(),
        );
        let id = game(0)?.id;
        assert_eq!(library.remove(0), Some((id, 0)));
        assert_eq!(library.remove(0), None);
        assert_eq!((library.rows(), library.len()), ([1].as_slice(), 1));
        assert_eq!(library.position(&id), None);
        assert_eq!(library.add(titled(0, "Zoo")?), Some(1));
        assert_eq!(library.rows(), [1, 0]);
        Ok(())
    }

    #[test]
    fn a_game_added_takes_its_row_and_leaves_the_indexes() -> Result<(), InvalidGameId> {
        let mut library = Library::new(
            vec![titled(0, "Advance Wars")?, titled(1, "Zelda")?],
            HashMap::new(),
        );
        let new = titled(2, "metroid")?;
        assert_eq!(library.add(new.clone()), Some(1));
        assert_eq!(library.rows(), [0, 2, 1]);
        assert_eq!(library.position(&new.id), Some(2));
        assert_eq!(library.add(new.clone()), None, "listed once");
        assert_eq!(library.len(), 3);
        let completed = Game {
            size: new.size + 1,
            ..new
        };
        assert_eq!(library.update(&completed), Some(2));
        assert_eq!(library.get(2), Some(&completed));
        assert_eq!(library.update(&game(3)?), None, "not listed");
        assert_eq!(library.by_activity(), [0, 2, 1], "equal times: by title");
        Ok(())
    }

    #[test]
    fn a_game_added_has_the_history_the_profile_kept_of_it() -> Result<(), InvalidGameId> {
        let mut library = Library::new(vec![game(0)?], HashMap::from([(game(1)?.id, played(20))]));
        assert_eq!(library.play(0), Play::default());
        assert_eq!(
            library.set_play(game(2)?.id, played(30)),
            None,
            "not listed"
        );
        library.add(game(1)?);
        library.add(game(2)?);
        assert_eq!((library.play(1), library.play(2)), (played(20), played(30)));
        assert_eq!(library.by_activity(), [2, 1, 0]);
        Ok(())
    }

    #[test]
    fn games_with_the_same_activity_keep_title_order() -> Result<(), InvalidGameId> {
        assert_eq!(library(3)?.by_activity(), [0, 1, 2]);

        let games = [titled(1, "METROID")?, titled(2, "Metroid")?];
        let mut reversed = games.clone();
        reversed.reverse();
        for listed in [games.clone(), reversed] {
            let library = Library::new(listed.into(), HashMap::new());
            assert_eq!(library.by_activity(), [0, 1]);
            assert_eq!(
                [library.get(0), library.get(1)],
                [Some(&games[0]), Some(&games[1])],
                "titles that differ only in case go by id, however listed"
            );
        }
        Ok(())
    }
}
