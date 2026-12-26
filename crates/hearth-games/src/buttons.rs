//! Where a console's buttons are on the player's controller (ADR 0034).
//!
//! An engine reads a gamepad by positions and has the buttons of its console
//! at fixed ones: the original layout. Another layout gives, for each button of
//! the player's controller, the position the game is to see instead, which the
//! compositor has InputPlumber apply.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A button of a gamepad, in the positions of the Linux gamepad specification.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Position {
    South,
    East,
    North,
    West,
    L1,
    R1,
    L2,
    R2,
    L3,
    R3,
    Select,
    Start,
}

impl Position {
    pub const ALL: [Self; 12] = [
        Self::South,
        Self::East,
        Self::North,
        Self::West,
        Self::L1,
        Self::R1,
        Self::L2,
        Self::R2,
        Self::L3,
        Self::R3,
        Self::Select,
        Self::Start,
    ];
}

/// A button of a console's own controller, by the mark on it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameButton {
    #[serde(rename = "1")]
    One,
    #[serde(rename = "2")]
    Two,
    A,
    B,
    C,
    X,
    Y,
    Z,
    L,
    R,
    Mode,
    /// On the console itself, for the Master System.
    Pause,
    Cross,
    Circle,
    Square,
    Triangle,
    L1,
    R1,
    L2,
    R2,
    L3,
    R3,
    Select,
    Start,
}

/// The marks on the face buttons of the player's controller.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub enum ButtonMarks {
    /// Not known.
    #[default]
    Unknown,
    Xbox,
    PlayStation,
    Nintendo,
}

/// What an app says of the buttons in its hints: those of the controller last used.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ControllerHints {
    pub marks: ButtonMarks,
    /// Whether the right button confirms, and not the bottom one.
    pub confirms_right: bool,
}

impl ControllerHints {
    /// The value of the `{confirm_button}` placeholder.
    pub(crate) fn confirm_button(self) -> &'static str {
        if self.confirms_right {
            "right"
        } else {
            "bottom"
        }
    }
}

impl ButtonMarks {
    pub const ALL: [Self; 4] = [Self::Unknown, Self::Xbox, Self::PlayStation, Self::Nintendo];

    /// The value of the `{button_labels}` placeholder.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "position",
            Self::Xbox => "xbox",
            Self::PlayStation => "playstation",
            Self::Nintendo => "nintendo",
        }
    }

    /// Where the controller has a button with the mark of `button`.
    fn position(self, button: GameButton) -> Option<Position> {
        let [south, east, west, north] = match self {
            Self::Unknown => return None,
            Self::Xbox => [GameButton::A, GameButton::B, GameButton::X, GameButton::Y],
            Self::PlayStation => [
                GameButton::Cross,
                GameButton::Circle,
                GameButton::Square,
                GameButton::Triangle,
            ],
            Self::Nintendo => [GameButton::B, GameButton::A, GameButton::Y, GameButton::X],
        };
        [
            (south, Position::South),
            (east, Position::East),
            (west, Position::West),
            (north, Position::North),
        ]
        .into_iter()
        .find_map(|(mark, position)| (mark == button).then_some(position))
    }
}

/// How the buttons of a console are laid out on the player's controller.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ButtonLayout {
    /// Each button where the console's own controller has it.
    #[default]
    Original,
    /// Each button on the one with the same mark, on a controller that has
    /// such marks.
    Matching,
}

/// Where each button of a console is on the player's controller; no two are at
/// one place.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ButtonPlaces(BTreeMap<GameButton, Position>);

impl ButtonPlaces {
    /// The console's buttons, each with its place.
    pub fn iter(&self) -> impl Iterator<Item = (GameButton, Position)> {
        self.0.iter().map(|(&button, &place)| (button, place))
    }

    pub fn get(&self, button: GameButton) -> Option<Position> {
        self.0.get(&button).copied()
    }

    /// The console's button at `place`, if any.
    pub fn at(&self, place: Position) -> Option<GameButton> {
        self.iter()
            .find_map(|(button, at)| (at == place).then_some(button))
    }

    /// Moves `button` to `place`; the button that was there takes its old one.
    pub fn put(&mut self, button: GameButton, place: Position) {
        let Some(old) = self.get(button) else {
            return;
        };
        for at in self.0.values_mut().filter(|at| **at == place) {
            *at = old;
        }
        self.0.insert(button, place);
    }

    /// A place that two buttons share.
    fn shared(&self) -> Option<Position> {
        Position::ALL
            .into_iter()
            .find(|position| self.0.values().filter(|&place| place == position).count() > 1)
    }
}

/// What a game sees for each button of the player's controller, in the order of
/// [`Position::ALL`]; none for a button that does nothing in the game.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SeenButtons(pub [Option<Position>; Position::ALL.len()]);

impl Default for SeenButtons {
    /// Every button as itself.
    fn default() -> Self {
        Self(Position::ALL.map(Some))
    }
}

/// The places of a console's buttons, as its engine's manifest gives them.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsoleButtons {
    /// Where the engine reads each button.
    original: ButtonPlaces,
    /// Where the matching layout has the buttons whose mark no controller has,
    /// when it is not where the original one has them.
    #[serde(default)]
    matching: BTreeMap<GameButton, Position>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum ButtonsError {
    #[error("two buttons at {0:?} in the original layout")]
    SharedOriginalPlace(Position),
    #[error("two buttons at {place:?} in the matching layout of {marks:?} controllers")]
    SharedMatchingPlace { place: Position, marks: ButtonMarks },
    #[error("a matching place for {0:?}, which the original layout does not have")]
    NotAnOriginalButton(GameButton),
    #[error("a matching place for {0:?}, whose mark controllers have")]
    MarkedButton(GameButton),
}

impl ConsoleButtons {
    /// Checks that no layout has two buttons at one place, and that every
    /// matching place is of use.
    pub(crate) fn check(&self) -> Result<(), ButtonsError> {
        if let Some(place) = self.original.shared() {
            return Err(ButtonsError::SharedOriginalPlace(place));
        }
        for &button in self.matching.keys() {
            if !self.original.0.contains_key(&button) {
                return Err(ButtonsError::NotAnOriginalButton(button));
            }
            if ButtonMarks::ALL
                .iter()
                .any(|marks| marks.position(button).is_some())
            {
                return Err(ButtonsError::MarkedButton(button));
            }
        }
        for marks in ButtonMarks::ALL {
            if let Some(place) = self.places(ButtonLayout::Matching, marks).shared() {
                return Err(ButtonsError::SharedMatchingPlace { place, marks });
            }
        }
        Ok(())
    }

    /// The console's buttons, each with its place in the original layout.
    pub fn original(&self) -> impl Iterator<Item = (GameButton, Position)> {
        self.original.iter()
    }

    /// Where `layout` has each button on a controller with `marks`. The
    /// matching layout is the original one on a controller that has the marks
    /// of none of the console's buttons.
    pub fn places(&self, layout: ButtonLayout, marks: ButtonMarks) -> ButtonPlaces {
        let is_marked = self
            .original()
            .any(|(button, _)| marks.position(button).is_some());
        if layout == ButtonLayout::Original || !is_marked {
            return self.original.clone();
        }
        let places = self.original().map(|(button, original)| {
            let place = marks
                .position(button)
                .or_else(|| self.matching.get(&button).copied())
                .unwrap_or(original);
            (button, place)
        });
        ButtonPlaces(places.collect())
    }

    /// Whether `places` has every button of the console, and no other, each at
    /// a place of its own.
    pub fn accepts(&self, places: &ButtonPlaces) -> bool {
        places.0.keys().eq(self.original.0.keys()) && places.shared().is_none()
    }

    /// What the game sees for each button of a controller with the console's
    /// buttons at `places`. A button with none of them on it stays itself,
    /// unless the game would take it for one of the console's.
    pub fn seen(&self, places: &ButtonPlaces) -> SeenButtons {
        SeenButtons(Position::ALL.map(|position| match places.at(position) {
            Some(button) => self.original.get(button),
            None => (!self.original().any(|(_, place)| place == position)).then_some(position),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Position::{East, L1, North, R1, South, West};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const NES: &str = "[original]\na = \"east\"\nb = \"south\"\n";
    const SIX_BUTTONS: &str = "[original]\n\
        a = \"west\"\nb = \"south\"\nc = \"east\"\nx = \"l1\"\ny = \"north\"\nz = \"r1\"\n\
        [matching]\nc = \"r1\"\nz = \"l1\"\n";

    fn console(manifest: &str) -> Result<ConsoleButtons, Box<dyn std::error::Error>> {
        let buttons: ConsoleButtons = toml::from_str(manifest)?;
        buttons.check()?;
        Ok(buttons)
    }

    fn seen(console: &ConsoleButtons, layout: ButtonLayout, marks: ButtonMarks) -> SeenButtons {
        console.seen(&console.places(layout, marks))
    }

    /// The buttons that change, with what the game sees for them.
    fn changes(seen: SeenButtons) -> Vec<(Position, Option<Position>)> {
        Position::ALL
            .into_iter()
            .zip(seen.0)
            .filter(|&(position, seen)| seen != Some(position))
            .collect()
    }

    #[test]
    fn the_original_layout_changes_no_button() -> TestResult {
        for manifest in [NES, SIX_BUTTONS] {
            let console = console(manifest)?;
            for marks in ButtonMarks::ALL {
                assert_eq!(
                    seen(&console, ButtonLayout::Original, marks),
                    SeenButtons::default()
                );
            }
        }
        Ok(())
    }

    #[test]
    fn the_matching_layout_puts_a_on_the_button_marked_a() -> TestResult {
        let console = console(NES)?;
        assert_eq!(
            changes(seen(&console, ButtonLayout::Matching, ButtonMarks::Xbox)),
            [(South, Some(East)), (East, Some(South))]
        );
        assert_eq!(
            changes(seen(
                &console,
                ButtonLayout::Matching,
                ButtonMarks::Nintendo
            )),
            []
        );
        Ok(())
    }

    #[test]
    fn buttons_without_a_counterpart_take_their_matching_place() -> TestResult {
        assert_eq!(
            changes(seen(
                &console(SIX_BUTTONS)?,
                ButtonLayout::Matching,
                ButtonMarks::Xbox
            )),
            [
                (South, Some(West)),
                (East, Some(South)),
                (West, Some(L1)),
                (L1, Some(R1)),
                (R1, Some(East)),
            ]
        );
        assert_eq!(
            changes(seen(
                &console(SIX_BUTTONS)?,
                ButtonLayout::Matching,
                ButtonMarks::Nintendo
            )),
            [
                (East, Some(West)),
                (North, Some(L1)),
                (West, Some(North)),
                (L1, Some(R1)),
                (R1, Some(East)),
            ]
        );
        Ok(())
    }

    #[test]
    fn a_playstation_controller_has_the_marks_of_its_console() -> TestResult {
        let console = console(
            "[original]\n\
             cross = \"east\"\ncircle = \"south\"\nsquare = \"north\"\ntriangle = \"west\"\n",
        )?;
        assert_eq!(
            changes(seen(
                &console,
                ButtonLayout::Matching,
                ButtonMarks::PlayStation
            )),
            [
                (South, Some(East)),
                (East, Some(South)),
                (North, Some(West)),
                (West, Some(North)),
            ]
        );
        Ok(())
    }

    #[test]
    fn a_controller_without_the_marks_keeps_the_original_layout() -> TestResult {
        let console = console(SIX_BUTTONS)?;
        for marks in [ButtonMarks::Unknown, ButtonMarks::PlayStation] {
            assert_eq!(
                seen(&console, ButtonLayout::Matching, marks),
                SeenButtons::default()
            );
        }
        Ok(())
    }

    #[test]
    fn a_place_that_a_button_left_does_nothing() -> TestResult {
        let console = console("[original]\na = \"west\"\nb = \"south\"\n")?;
        assert_eq!(
            changes(seen(&console, ButtonLayout::Matching, ButtonMarks::Xbox)),
            [(South, Some(West)), (East, Some(South)), (West, None)]
        );
        Ok(())
    }

    #[test]
    fn a_button_put_on_another_takes_its_place() -> TestResult {
        let console = console(NES)?;
        let mut places = console.places(ButtonLayout::Original, ButtonMarks::Xbox);
        places.put(GameButton::A, South);
        assert_eq!(
            changes(console.seen(&places)),
            [(South, Some(East)), (East, Some(South))]
        );
        places.put(GameButton::A, R1);
        assert_eq!(
            changes(console.seen(&places)),
            [(South, None), (East, Some(South)), (R1, Some(East))]
        );
        assert!(console.accepts(&places));
        Ok(())
    }

    #[test]
    fn places_of_another_console_are_not_accepted() -> TestResult {
        let six = console(SIX_BUTTONS)?;
        let two = console(NES)?;
        let places = two.places(ButtonLayout::Original, ButtonMarks::Unknown);
        assert!(!six.accepts(&places));
        let shared: ButtonPlaces = toml::from_str("a = \"east\"\nb = \"east\"")?;
        assert!(!two.accepts(&shared));
        Ok(())
    }

    #[test]
    fn refuses_two_buttons_at_one_place() -> TestResult {
        let shared: ConsoleButtons = toml::from_str("original = { a = \"east\", b = \"east\" }")?;
        assert_eq!(
            shared.check(),
            Err(ButtonsError::SharedOriginalPlace(Position::East))
        );
        let covered: ConsoleButtons =
            toml::from_str("original = { a = \"west\", b = \"south\", c = \"east\" }")?;
        assert_eq!(
            covered.check(),
            Err(ButtonsError::SharedMatchingPlace {
                place: Position::East,
                marks: ButtonMarks::Xbox
            })
        );
        Ok(())
    }

    #[test]
    fn refuses_a_matching_place_of_no_use() -> TestResult {
        let marked: ConsoleButtons = toml::from_str(
            "original = { a = \"east\", b = \"south\" }\nmatching = { a = \"south\" }",
        )?;
        assert_eq!(
            marked.check(),
            Err(ButtonsError::MarkedButton(GameButton::A))
        );
        let absent: ConsoleButtons =
            toml::from_str("original = { a = \"east\" }\nmatching = { z = \"l1\" }")?;
        assert_eq!(
            absent.check(),
            Err(ButtonsError::NotAnOriginalButton(GameButton::Z))
        );
        Ok(())
    }
}
