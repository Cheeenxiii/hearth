//! The options panel of a game, and the pages it opens
//! (`docs/design/content.md`, "Game options", "Game details" and "Buttons of
//! a game").

use hearth_games::{ButtonMarks, ConsoleButtons, GameButton, Position};

use super::{Action, Direction, step_in};

/// The choice of a button closes by itself after this long.
pub const CHOOSE_BUTTON_MS: u64 = 5000;

/// An entry of the panel, in its order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GameOption {
    /// Resumes the game when it is the suspended one.
    Play,
    Details,
    /// Shows for a game whose engine places the buttons of its console.
    Buttons,
    /// Shows while the game is the suspended one.
    Close,
}

/// What the entries that do not always show depend on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct GameConditions {
    pub(super) suspended: bool,
    pub(super) has_buttons: bool,
}

/// A page over the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GamePage {
    Details,
    Buttons(ButtonsPage),
}

/// The page of the buttons of a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ButtonsPage {
    pub focus: ButtonsRow,
    /// While the player is asked for the button to put the focused one on.
    pub question: Option<ButtonQuestion>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ButtonQuestion {
    /// When it closes by itself.
    pub until_ms: u64,
    /// The marks of the controller that asked, which the places on the page
    /// are for: the answer may come from another one.
    pub marks: ButtonMarks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ButtonsRow {
    /// Left and right change it.
    Layout,
    /// A button of the game's console: A asks where to put it.
    Button(GameButton),
}

impl ButtonsRow {
    pub(super) fn all(console: &ConsoleButtons) -> Vec<Self> {
        let buttons = console.original().map(|(button, _)| Self::Button(button));
        std::iter::once(Self::Layout).chain(buttons).collect()
    }
}

impl ButtonsPage {
    pub(super) const OPENED: Self = Self {
        focus: ButtonsRow::Layout,
        question: None,
    };

    /// The console's button the player is asked to place.
    pub fn choosing(&self) -> Option<GameButton> {
        match (self.focus, self.question) {
            (ButtonsRow::Button(button), Some(_)) => Some(button),
            _ => None,
        }
    }
}

/// The panel of `game`, from its opening until it closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Options {
    pub game: usize,
    pub focus: GameOption,
    pub page: Option<GamePage>,
}

impl Options {
    pub(super) fn new(game: usize) -> Self {
        Self {
            game,
            focus: GameOption::Play,
            page: None,
        }
    }

    pub(super) fn entries(conditions: GameConditions) -> Vec<GameOption> {
        [
            (GameOption::Play, true),
            (GameOption::Details, true),
            (GameOption::Buttons, conditions.has_buttons),
            (GameOption::Close, conditions.suspended),
        ]
        .into_iter()
        .filter_map(|(entry, shows)| shows.then_some(entry))
        .collect()
    }

    /// Moves up or down the panel; false at an end.
    pub(super) fn move_focus(&mut self, direction: Direction, conditions: GameConditions) -> bool {
        step_in(&Self::entries(conditions), Some(self.focus), direction)
            .inspect(|&entry| self.focus = entry)
            .is_some()
    }

    /// Focus leaves Close with the game, for the entry before it.
    pub(super) fn settle(&mut self, conditions: GameConditions) {
        if let Some(&last) = Self::entries(conditions).last() {
            self.focus = self.focus.min(last);
        }
    }

    pub fn buttons_page(&self) -> Option<ButtonsPage> {
        match self.page {
            Some(GamePage::Buttons(page)) => Some(page),
            _ => None,
        }
    }

    /// Nothing asks for a button any more.
    pub(super) fn without_choice(mut self) -> Self {
        if let Some(GamePage::Buttons(page)) = &mut self.page {
            page.question = None;
        }
        self
    }
}

/// The button of the controller that `action` comes from; none for a direction
/// and for HOME, which no game's button can be put on.
pub(super) fn position_of(action: Action) -> Option<Position> {
    match action {
        Action::Accept => Some(Position::South),
        Action::Back => Some(Position::East),
        Action::Context => Some(Position::West),
        Action::Action => Some(Position::North),
        Action::L1 => Some(Position::L1),
        Action::R1 => Some(Position::R1),
        Action::L2 => Some(Position::L2),
        Action::R2 => Some(Position::R2),
        Action::L3 => Some(Position::L3),
        Action::R3 => Some(Position::R3),
        Action::Select => Some(Position::Select),
        Action::Option => Some(Position::Start),
        Action::Up
        | Action::Down
        | Action::Left
        | Action::Right
        | Action::Guide
        | Action::Quick => None,
    }
}
