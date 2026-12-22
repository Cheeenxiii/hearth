//! The games the shell shows: the games of `hearth-library` that an
//! installed engine runs, in title order, then by id.
//!
//! The state refers to a game by its index, which never changes while the
//! shell runs: an import adds games after the others, and a game removed
//! keeps its index, which it has again if it comes back. The library lists
//! the games on the console in title order, by their row.

use std::cmp::Reverse;

use hearth_games::{Engines, GameId, SystemId};
use hearth_library::Game;
use unicode_normalization::UnicodeNormalization as _;
use unicode_normalization::char::is_combining_mark;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Library {
    /// Every game the console has held since the shell started, by its index.
    games: Vec<Game>,
    /// The index of the game at each row; none for a game removed.
    rows: Vec<usize>,
}

/// What a title that does not start with a letter is filed under.
const NO_LETTER: char = '#';

/// The place of a game in title order: the titles that do not start with a
/// letter, then the others by their letter. Neither accents nor case count.
fn title_order(game: &Game) -> (bool, char, String, GameId) {
    let title: String = without_accents(&game.title).collect();
    let letter = letter(&title);
    (letter != NO_LETTER, letter, title, game.id)
}

fn without_accents(title: &str) -> impl Iterator<Item = char> {
    title
        .nfkd()
        .filter(|&c| !is_combining_mark(c))
        .flat_map(char::to_lowercase)
}

/// The letter a title is filed under: its first one, in upper case and without
/// its accents, in whatever script it is; [`NO_LETTER`] for a digit or a sign.
fn letter(title: &str) -> char {
    without_accents(title)
        .next()
        .filter(|first| first.is_alphabetic())
        .and_then(|first| first.to_uppercase().next())
        .unwrap_or(NO_LETTER)
}

impl Library {
    pub fn new(mut games: Vec<Game>) -> Self {
        games.sort_by_cached_key(title_order);
        let rows = (0..games.len()).collect();
        Self { games, rows }
    }

    /// The games of `games` that an engine of `engines` runs.
    pub fn playable(mut games: Vec<Game>, engines: &Engines) -> Self {
        games.retain(|game| engines.for_system(game.system).is_some());
        Self::new(games)
    }

    /// The number of games on the console.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The game at `index`, on the console or removed: what still names a
    /// game removed, such as a notice, has its title from here.
    pub fn get(&self, index: usize) -> Option<&Game> {
        self.games.get(index)
    }

    /// The index of a game, on the console or removed.
    pub fn position(&self, id: &GameId) -> Option<usize> {
        self.games.iter().position(|game| &game.id == id)
    }

    /// The indexes of the games on the console, in title order.
    pub fn rows(&self) -> &[usize] {
        &self.rows
    }

    /// The letter that the title of the game at `index` is filed under.
    pub fn letter(&self, index: usize) -> char {
        self.get(index)
            .map_or(NO_LETTER, |game| letter(&game.title))
    }

    /// Whether a game on the console is of `system`.
    pub fn has_system(&self, system: SystemId) -> bool {
        self.rows
            .iter()
            .any(|&index| self.games[index].system == system)
    }

    /// The row of the game at `index`, in title order.
    fn row(&self, index: usize) -> Option<usize> {
        self.rows.iter().position(|&game| game == index)
    }

    /// Lists a game that is new, or that was removed, with its new record.
    /// False for a game already listed.
    pub fn add(&mut self, game: Game) -> bool {
        let known = self.position(&game.id);
        if known.is_some_and(|index| self.row(index).is_some()) {
            return false;
        }
        let key = title_order(&game);
        let row = self
            .rows
            .partition_point(|&listed| title_order(&self.games[listed]) < key);
        let index = match known {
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
        true
    }

    /// Lists the game at `index` no more. False for a game not listed.
    pub fn remove(&mut self, index: usize) -> bool {
        let Some(row) = self.row(index) else {
            return false;
        };
        self.rows.remove(row);
        true
    }

    /// Replaces the record of a game, as the library holds it after play; its
    /// index, returned, and its row do not change.
    pub fn update(&mut self, game: Game) -> Option<usize> {
        let index = self.position(&game.id)?;
        self.games[index] = game;
        Some(index)
    }

    /// Every game on the console, most recent activity first: its last play, or for a
    /// game never played the time it was added. Equal times keep title order.
    pub fn by_activity(&self) -> Vec<usize> {
        let mut games = self.rows.clone();
        games.sort_by_key(|&index| {
            let game = &self.games[index];
            Reverse(game.last_played.unwrap_or(game.added))
        });
        games
    }

    /// Every game on the console, the longest played first. Equal times keep
    /// title order.
    pub fn by_play_time(&self) -> Vec<usize> {
        let mut games = self.rows.clone();
        games.sort_by_key(|&index| Reverse(self.games[index].play_time));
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
    fn a_title_is_filed_under_its_first_letter_without_accents() {
        for (title, filed) in [
            ("zelda", 'Z'),
            ("Élan", 'E'),
            ("E\u{301}lan", 'E'),
            ("Ａdvance", 'A'),
            ("1942", '#'),
            ("'98 Cup", '#'),
            ("Ёлка", 'Е'),
            ("ガンダム", 'カ'),
            ("", '#'),
        ] {
            assert_eq!(letter(title), filed, "{title}");
        }
    }

    #[test]
    fn title_order_keeps_each_letter_together() -> Result<(), InvalidGameId> {
        let titles = [
            "zelda",
            "Éclair",
            "カービィ",
            "echo",
            "[8] Eyes",
            "Metroid",
            "E.T.",
            "1942",
        ];
        let games = titles.iter().enumerate();
        let games = games.map(|(index, title)| titled(index, title));
        let library = Library::new(games.collect::<Result<_, _>>()?);
        let titles: Vec<_> = (0..library.len())
            .filter_map(|index| library.get(index))
            .map(|game| game.title.as_str())
            .collect();
        assert_eq!(
            titles,
            [
                "1942",
                "[8] Eyes",
                "E.T.",
                "echo",
                "Éclair",
                "Metroid",
                "zelda",
                "カービィ"
            ]
        );
        Ok(())
    }

    #[test]
    fn the_longest_played_come_first_then_title_order() -> Result<(), InvalidGameId> {
        let played_for = |index, seconds| {
            Ok(Game {
                play_time: Duration::from_secs(seconds),
                ..game(index)?
            })
        };
        let library = Library::new(vec![
            game(0)?,
            played_for(1, 60)?,
            game(2)?,
            played_for(3, 90)?,
        ]);
        assert_eq!(library.by_play_time(), [3, 1, 0, 2]);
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
        assert!(library.add(new.clone()));
        assert_eq!(library.rows(), [0, 2, 1]);
        assert_eq!(library.position(&new.id), Some(2));
        assert!(!library.add(new), "listed once");
        assert_eq!(library.len(), 3);
        assert_eq!(library.by_activity(), [0, 2, 1], "equal times: by title");
        Ok(())
    }

    #[test]
    fn a_game_removed_leaves_its_row_and_comes_back_under_its_index() -> Result<(), InvalidGameId> {
        let mut library = library(3)?;
        assert!(library.remove(1));
        assert!(!library.remove(1), "removed once");
        assert_eq!((library.rows(), library.len()), (&[0, 2][..], 2));
        assert_eq!(library.by_activity(), [0, 2]);
        assert_eq!(library.get(1), Some(&game(1)?), "what names it still can");

        let renamed = Game {
            play_time: Duration::from_secs(60),
            ..titled(1, "zelda")?
        };
        assert!(library.add(renamed.clone()));
        assert_eq!(library.rows(), [0, 2, 1], "by its new title");
        assert_eq!(library.get(1), Some(&renamed));
        assert!(!library.add(renamed), "listed once");

        for index in 0..3 {
            library.remove(index);
        }
        assert!(library.is_empty());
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
