//! The options panel of a game, and the pages it opens
//! (`docs/design/content.md`, "Game options", "Game details" and "Buttons of
//! a game").

use hearth_games::{ButtonMarks, GameButton, Position};

use super::{Direction, step_in};

/// The buttons of the controller, as the page has them on each side of its
/// drawing, down.
const LEFT_SIDE: [Position; 4] = [Position::Select, Position::L2, Position::L1, Position::L3];
const RIGHT_SIDE: [Position; 8] = [
    Position::Start,
    Position::R2,
    Position::R1,
    Position::North,
    Position::West,
    Position::East,
    Position::South,
    Position::R3,
];

/// An entry of the panel, in its order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GameOption {
    /// Resumes the game when it is the suspended one. Shows for a game that the console runs.
    Play,
    Details,
    /// Shows for a game whose engine places the buttons of its console.
    Buttons,
    /// Shows while the game is the suspended one.
    Close,
    /// Shows while the game has no unit.
    Remove,
}

/// What the entries that do not always show depend on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct GameConditions {
    pub(super) suspended: bool,
    /// The machine runs its system.
    pub(super) runs: bool,
    pub(super) removable: bool,
    pub(super) has_buttons: bool,
}

/// A page over the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GamePage {
    /// With the row that the player moved the focus to, if they did.
    Details(Option<DetailsRow>),
    /// What was added to the game, over its details.
    Additions(AdditionsPage),
    Buttons(ButtonsPage),
}

/// A row of the details that opens something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DetailsRow {
    /// Shows for a game that something was added to.
    Additions,
    /// Shows while the game has no unit.
    Remove,
}

/// The page of what was added to a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AdditionsPage {
    /// Has the focus while there is a previous version.
    pub focus: PreviousRow,
    /// The first line that shows of the list of what was added.
    pub first_line: usize,
}

impl AdditionsPage {
    pub(super) const OPENED: Self = Self {
        focus: PreviousRow::GoBack,
        first_line: 0,
    };
}

/// What can be done with the previous version of a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PreviousRow {
    GoBack,
    Delete,
}

/// The page of the buttons of a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ButtonsPage {
    pub focus: ButtonsFocus,
    /// The list over the page, while the player chooses what the focused
    /// button does.
    pub choice: Option<ButtonChoice>,
}

/// The buttons of the game's console, to choose from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ButtonChoice {
    pub focus: GameButton,
    /// The marks of the controller that opened the list, which the places on
    /// screen are for: the choice may come from another one.
    pub marks: ButtonMarks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ButtonsFocus {
    /// Left and right change it.
    Layout,
    /// A button of the player's controller: A lists what it can do.
    Button(Position),
}

impl ButtonsFocus {
    /// The next one in `direction`; none at an edge. The layout is above both
    /// sides, and leads to the left one.
    pub(super) fn step(self, direction: Direction) -> Option<Self> {
        let Self::Button(position) = self else {
            return (direction == Direction::Down).then_some(Self::Button(LEFT_SIDE[0]));
        };
        let row = |side: &[Position]| side.iter().position(|&it| it == position);
        let (side, other, across, row): (&[_], &[Position], _, _) = match row(&LEFT_SIDE) {
            Some(row) => (&LEFT_SIDE, &RIGHT_SIDE, Direction::Right, row),
            None => (&RIGHT_SIDE, &LEFT_SIDE, Direction::Left, row(&RIGHT_SIDE)?),
        };
        match direction {
            Direction::Up if row == 0 => Some(Self::Layout),
            Direction::Up | Direction::Down => {
                step_in(side, Some(position), direction).map(Self::Button)
            }
            _ if direction == across => other.get(row).or(other.last()).copied().map(Self::Button),
            _ => None,
        }
    }
}

impl ButtonsPage {
    pub(super) const OPENED: Self = Self {
        focus: ButtonsFocus::Layout,
        choice: None,
    };

    /// The buttons of the controller, those on the left of its drawing first.
    pub fn positions() -> impl Iterator<Item = (Position, Side)> {
        let left = LEFT_SIDE.map(|position| (position, Side::Left));
        let right = RIGHT_SIDE.map(|position| (position, Side::Right));
        left.into_iter().chain(right)
    }
}

/// Where the page has a button, beside the drawing of the controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// The panel of `game`, from its opening until it closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Options {
    pub game: usize,
    pub focus: GameOption,
    pub page: Option<GamePage>,
}

impl Options {
    pub(super) fn new(game: usize, conditions: GameConditions) -> Self {
        let mut options = Self {
            game,
            focus: GameOption::Play,
            page: None,
        };
        options.settle(conditions);
        options
    }

    pub(super) fn entries(conditions: GameConditions) -> Vec<GameOption> {
        [
            (GameOption::Play, conditions.runs || conditions.suspended),
            (GameOption::Details, true),
            (GameOption::Buttons, conditions.has_buttons),
            (GameOption::Close, conditions.suspended),
            (GameOption::Remove, conditions.removable),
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

    /// Focus leaves an entry that went for Game details, and not for Remove
    /// game, which may have come in its place.
    pub(super) fn settle(&mut self, conditions: GameConditions) {
        if !Self::entries(conditions).contains(&self.focus) {
            self.focus = GameOption::Details;
        }
    }

    pub fn buttons_page(&self) -> Option<ButtonsPage> {
        match self.page {
            Some(GamePage::Buttons(page)) => Some(page),
            _ => None,
        }
    }

    /// The list of what a button does is closed.
    pub(super) fn without_choice(mut self) -> Self {
        if let Some(GamePage::Buttons(page)) = &mut self.page {
            page.choice = None;
        }
        self
    }
}
