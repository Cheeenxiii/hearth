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
    /// Shows for a game while the library shows.
    Favourite,
    /// Shows on a wide screen.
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
    pub(super) markable: bool,
    pub(super) has_buttons: bool,
    /// The details have a page of their own: on a narrow screen, the options are
    /// on the page that tells them.
    pub(super) details_apart: bool,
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
        Self {
            game,
            focus: Self::entries(conditions)
                .first()
                .copied()
                .unwrap_or(GameOption::Details),
            page: None,
        }
    }

    pub(super) fn entries(conditions: GameConditions) -> Vec<GameOption> {
        [
            (GameOption::Play, conditions.runs || conditions.suspended),
            (GameOption::Favourite, conditions.markable),
            (GameOption::Details, conditions.details_apart),
            (GameOption::Buttons, conditions.has_buttons),
            (GameOption::Close, conditions.suspended),
            (GameOption::Remove, conditions.removable),
        ]
        .into_iter()
        .filter_map(|(entry, shows)| shows.then_some(entry))
        .collect()
    }

    /// Moves to the entry before or after; false at an end.
    pub(super) fn move_focus(&mut self, direction: Direction, conditions: GameConditions) -> bool {
        step_in(&Self::entries(conditions), Some(self.focus), direction)
            .inspect(|&entry| self.focus = entry)
            .is_some()
    }

    /// Focus leaves an entry that went for Game details, or else for the first
    /// one, and not for Remove game, which may have come in its place.
    pub(super) fn settle(&mut self, conditions: GameConditions) {
        let entries = Self::entries(conditions);
        if !conditions.details_apart && self.page == Some(GamePage::Details) {
            self.page = None;
        }
        if !entries.contains(&self.focus) {
            self.focus = if entries.contains(&GameOption::Details) {
                GameOption::Details
            } else {
                entries.first().copied().unwrap_or(self.focus)
            };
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
