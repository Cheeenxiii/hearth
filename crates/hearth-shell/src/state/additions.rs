//! The version of a game, what was added to it since it was imported, and the way back to its
//! previous version (`docs/design/content.md`, "Updates and add-ons of a game").

use hearth_games::{GameId, SystemId};
use hearth_library::{Additions, Game, PreviousVersion};

use super::add::vertical;
use super::options::{AdditionsPage, DetailsRow, PreviousRow};
use super::{
    Act, Confirm, Direction, Effect, GamePage, NoticeKind, Options, Screen, Shell, Subject,
};
use crate::importer::VersionCommand;

impl Shell {
    fn id_of(&self, game: usize) -> Option<GameId> {
        self.library.get(game).map(|game| game.id)
    }

    /// What was added to `game`, once it was read.
    pub fn additions(&self, game: usize) -> Option<&Additions> {
        let (of, additions) = self.additions.as_ref()?;
        (Some(*of) == self.id_of(game)).then_some(additions)
    }

    /// Its previous version, if it can go back to it: it is neither open nor changing.
    fn previous(&self, game: usize) -> Option<&PreviousVersion> {
        let is_free = self.is_removable(game) && !self.changing.contains(&self.id_of(game)?);
        self.additions(game)?.previous.as_ref().filter(|_| is_free)
    }

    /// The rows of the details that open something.
    pub fn details_rows(&self, game: usize) -> Vec<DetailsRow> {
        let has_additions = self
            .additions(game)
            .is_some_and(|additions| !additions.added.is_empty() || additions.previous.is_some());
        [
            (DetailsRow::Additions, has_additions),
            (DetailsRow::Remove, self.is_removable(game)),
        ]
        .into_iter()
        .filter_map(|(row, shows)| shows.then_some(row))
        .collect()
    }

    /// The row with the focus: the first one until the player moves, whichever comes.
    pub fn details_focus(&self, game: usize, focus: Option<DetailsRow>) -> Option<DetailsRow> {
        let rows = self.details_rows(game);
        let focus = focus.filter(|focus| rows.contains(focus));
        focus.or(rows.first().copied())
    }

    /// The rows about the previous version, over the list of what was added.
    pub fn previous_rows(&self, game: usize) -> &'static [PreviousRow] {
        match self.previous(game) {
            Some(_) => &[PreviousRow::GoBack, PreviousRow::Delete],
            None => &[],
        }
    }

    pub(super) fn open_details(&mut self, mut options: Options) -> Vec<Effect> {
        options.page = Some(GamePage::Details(None));
        self.screen = Screen::home(Some(options));
        self.read_additions(options.game)
    }

    fn read_additions(&self, game: usize) -> Vec<Effect> {
        let game = self.library.get(game);
        game.filter(|game| game.system == SystemId::Pc)
            .map(|game| Effect::Version(VersionCommand::Read(game.id)))
            .into_iter()
            .collect()
    }

    pub(super) fn act_details(
        &mut self,
        mut options: Options,
        focus: Option<DetailsRow>,
        action: Act,
        repeat: bool,
    ) -> Vec<Effect> {
        let rows = self.details_rows(options.game);
        let focus = self.details_focus(options.game, focus);
        match action {
            Act::Back => options.page = None,
            Act::Move(direction) => {
                match focus.and_then(|focus| vertical(&rows, focus, direction)) {
                    Some(row) => options.page = Some(GamePage::Details(Some(row))),
                    None => return self.boundary(Some(direction), repeat),
                }
            }
            Act::Accept => match focus {
                Some(DetailsRow::Additions) => {
                    options.page = Some(GamePage::Additions(AdditionsPage::OPENED));
                }
                Some(DetailsRow::Remove) => {
                    self.ask(Confirm::RemoveGame { game: options.game });
                    return Vec::new();
                }
                None => return Vec::new(),
            },
        }
        self.screen = Screen::home(Some(options));
        Vec::new()
    }

    /// Up and down go through the rows, then through the list by line.
    pub(super) fn act_additions(
        &mut self,
        mut options: Options,
        mut page: AdditionsPage,
        action: Act,
        repeat: bool,
    ) -> Vec<Effect> {
        let game = options.game;
        let rows = self.previous_rows(game);
        match action {
            Act::Back => {
                options.page = Some(GamePage::Details(Some(DetailsRow::Additions)));
                self.screen = Screen::home(Some(options));
                return Vec::new();
            }
            Act::Accept => {
                if rows.contains(&page.focus) {
                    self.ask(match page.focus {
                        PreviousRow::GoBack => Confirm::GoBack { game },
                        PreviousRow::Delete => Confirm::DeletePrevious { game },
                    });
                }
                return Vec::new();
            }
            Act::Move(Direction::Up) if page.first_line > 0 => page.first_line -= 1,
            Act::Move(direction) => {
                let row = rows
                    .contains(&page.focus)
                    .then(|| vertical(rows, page.focus, direction))
                    .flatten();
                match row {
                    Some(row) => page.focus = row,
                    None if direction == Direction::Down
                        && page.first_line < self.last_line(game) =>
                    {
                        page.first_line += 1;
                    }
                    None => return self.boundary(Some(direction), repeat),
                }
            }
        }
        options.page = Some(GamePage::Additions(page));
        self.screen = Screen::home(Some(options));
        Vec::new()
    }

    /// The first line that shows of the list of what was added, at its end.
    fn last_line(&self, game: usize) -> usize {
        let lines = self
            .additions(game)
            .map_or(0, |additions| additions.added.len());
        lines.saturating_sub(self.addition_lines.max(1))
    }

    /// The view shows this many lines of the list at once.
    pub(super) fn set_addition_lines(&mut self, lines: usize) {
        self.addition_lines = lines;
        self.settle_additions();
    }

    /// The page keeps what it shows: it closes once nothing is left of it.
    pub(super) fn settle_additions(&mut self) {
        let Some(mut options) = self.options() else {
            return;
        };
        let Some(GamePage::Additions(mut page)) = options.page else {
            return;
        };
        options.page = Some(
            if self
                .details_rows(options.game)
                .contains(&DetailsRow::Additions)
            {
                page.first_line = page.first_line.min(self.last_line(options.game));
                GamePage::Additions(page)
            } else {
                GamePage::Details(None)
            },
        );
        if let Some(shown) = self.options_mut() {
            *shown = options;
        }
    }

    /// The player confirmed that a game goes back: its details show, and then what it is.
    pub(super) fn go_back(&mut self, game: usize) -> Vec<Effect> {
        self.dismiss_dialog();
        let Some(id) = self.id_of(game).filter(|_| self.previous(game).is_some()) else {
            self.awaits_its_files(game);
            return Vec::new();
        };
        self.changing.insert(id);
        self.additions = None;
        self.settle_additions();
        vec![Effect::Version(VersionCommand::GoBack(id))]
    }

    pub(super) fn went_back(&mut self, id: GameId, game: Option<Game>) -> Vec<Effect> {
        self.changing.remove(&id);
        let went = game.is_some();
        let mut effects = match game {
            Some(game) => self.game_changed(game),
            None => self.read_shown_additions(&id),
        };
        if !went && let Some(game) = self.library.position(&id) {
            self.notify(NoticeKind::NotWentBack, Subject::Game(game));
        }
        effects.extend(self.measure_storage());
        // What was taken out can be added again.
        if self.import.copying().is_none() {
            effects.extend(self.scan_drives_again());
        }
        effects
    }

    /// The player confirmed that the previous version of a game is deleted.
    pub(super) fn delete_previous(&mut self, game: usize) -> Vec<Effect> {
        self.dismiss_dialog();
        let Some(id) = self.id_of(game).filter(|_| self.previous(game).is_some()) else {
            self.awaits_its_files(game);
            return Vec::new();
        };
        if let Some((_, additions)) = &mut self.additions {
            additions.previous = None;
        }
        self.settle_additions();
        vec![Effect::Version(VersionCommand::DeletePrevious(id))]
    }

    pub(super) fn previous_deleted(&mut self, id: GameId, deleted: bool) -> Vec<Effect> {
        if !deleted && let Some(game) = self.library.position(&id) {
            self.notify(NoticeKind::PreviousNotDeleted, Subject::Game(game));
        }
        let mut effects = self.read_shown_additions(&id);
        effects.extend(self.measure_storage());
        effects
    }

    /// The files of a game are no longer what they were.
    pub(super) fn game_changed(&mut self, game: Game) -> Vec<Effect> {
        let id = game.id;
        self.changing.remove(&id);
        if self.import.removes(&id) {
            return Vec::new();
        }
        let mut effects = self.add_game(game);
        effects.extend(self.read_shown_additions(&id));
        effects
    }

    /// Reads again what was added to a game, while its panel or one of its pages is open.
    fn read_shown_additions(&self, id: &GameId) -> Vec<Effect> {
        let shown = self.options().map(|options| options.game);
        shown
            .filter(|&game| self.id_of(game) == Some(*id))
            .map_or_else(Vec::new, |game| self.read_additions(game))
    }

    /// One read before the game changed is followed by another.
    pub(super) fn additions_read(&mut self, id: GameId, additions: Option<Additions>) {
        self.additions = additions.map(|additions| (id, additions));
        self.settle_additions();
    }
}
