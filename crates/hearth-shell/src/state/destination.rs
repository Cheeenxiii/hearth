//! The list of the games of the console that a find of a drive may go into, over Import's
//! list: which one it is for is a guess, which the player corrects there
//! (`docs/design/content.md`, "Which game it is for").

use hearth_games::GameId;
use hearth_library::Candidate;

use super::add::vertical;
use super::import::Import;
use super::{Act, Effect, ImportStep, Shell};

/// The list, while it is open.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DestinationPage {
    /// The position of the find among the games found.
    find: usize,
    /// A new game first, then those that it may go into, by title.
    games: Vec<Option<GameId>>,
    focus: usize,
}

impl DestinationPage {
    pub fn find(&self) -> usize {
        self.find
    }

    pub fn games(&self) -> &[Option<GameId>] {
        &self.games
    }

    pub fn focus(&self) -> usize {
        self.focus
    }
}

impl Import {
    pub fn destination(&self) -> Option<&DestinationPage> {
        self.choice()?.destination.as_ref()
    }

    /// The game of the console that the find at `position` goes into; none for a new game.
    pub fn goes_into(&self, position: usize) -> Option<GameId> {
        let chosen = self.choice()?.destinations.get(&position);
        match chosen {
            Some(&chosen) => chosen,
            None => self.games().get(position)?.goes_into().copied(),
        }
    }

    /// The find at `position`, for the game that the player had it go into, if they did.
    pub(super) fn destined(&self, position: usize) -> Option<Candidate> {
        let mut candidate = self.games().get(position)?.clone();
        if let Some(&game) = self.choice()?.destinations.get(&position) {
            candidate.send_to(game);
        }
        Some(candidate)
    }
}

impl Shell {
    /// The games that the player may have the focused find go into, by title; none when it
    /// is a game of its own whatever they say.
    fn destinations(&self) -> Option<(usize, Vec<GameId>)> {
        let position = self.import.focused_game()?;
        let find = self.import.games().get(position)?;
        if find.already_on_console() {
            return None;
        }
        let library = self.library.rows().iter();
        let games: Vec<_> = library
            .filter_map(|&game| self.library.get(game))
            .filter(|game| find.may_go_into(game))
            .map(|game| game.id)
            .collect();
        (!games.is_empty()).then_some((position, games))
    }

    /// Whether ≡ lists the games that the focused find may go into.
    pub fn offers_destinations(&self) -> bool {
        self.import.step() == Some(ImportStep::Choose) && self.destinations().is_some()
    }

    /// ≡ opens the list.
    pub(super) fn open_destinations(&mut self) {
        if self.import.step() != Some(ImportStep::Choose) {
            return;
        }
        let Some((find, games)) = self.destinations() else {
            return;
        };
        let games: Vec<_> = [None]
            .into_iter()
            .chain(games.into_iter().map(Some))
            .collect();
        let goes_into = self.import.goes_into(find);
        let focus = games.iter().position(|&game| game == goes_into);
        if let Some(choice) = self.import.choice_mut() {
            choice.destination = Some(DestinationPage {
                find,
                games,
                focus: focus.unwrap_or(0),
            });
        }
    }

    pub(super) fn act_destination(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        let Some(choice) = self.import.choice_mut() else {
            return Vec::new();
        };
        let Some(page) = &mut choice.destination else {
            return Vec::new();
        };
        match action {
            Act::Back => choice.destination = None,
            Act::Accept => {
                if let Some(&game) = page.games.get(page.focus) {
                    choice.destinations.insert(page.find, game);
                }
                choice.destination = None;
            }
            Act::Move(direction) => {
                let all: Vec<_> = (0..page.games.len()).collect();
                match vertical(&all, page.focus, direction) {
                    Some(focus) => page.focus = focus,
                    None => return self.boundary(Some(direction), repeat),
                }
            }
        }
        Vec::new()
    }
}
