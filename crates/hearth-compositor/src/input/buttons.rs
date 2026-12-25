//! What a controller does in the program in front: the buttons games see
//! (ADR 0034), or the pointer it moves (ADR 0056).
//!
//! The shell gives, for each family of labels, the button games see for each
//! button of a controller. InputPlumber applies it: while a game has focus,
//! the controller's device profile holds one mapping per button that moves,
//! on top of the mappings of the profile InputPlumber gave it, one of which
//! sends the quick button to the shell (ADR 0012). A pointer is made in the
//! same way, by mappings to the mouse that InputPlumber has beside the virtual
//! gamepad.

use serde::{Deserialize, Serialize};
use yaml_serde::{Mapping, Value};

use crate::input::ConfirmPlace;

/// A button that games may see as another, in the positions of the Linux
/// gamepad specification, as `hearth_shell_v1.game_button` numbers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    const ALL: [Position; 12] = [
        Position::South,
        Position::East,
        Position::North,
        Position::West,
        Position::L1,
        Position::R1,
        Position::L2,
        Position::R2,
        Position::L3,
        Position::R3,
        Position::Select,
        Position::Start,
    ];

    /// InputPlumber's name of the button, and of the trigger of L2 and R2. The
    /// names follow the codes of the kernel's xpad driver, where North is the
    /// X of an Xbox controller, at the left, and West its Y, at the top.
    fn name(self) -> &'static str {
        match self {
            Position::South => "South",
            Position::East => "East",
            Position::North => "West",
            Position::West => "North",
            Position::L1 => "LeftBumper",
            Position::R1 => "RightBumper",
            Position::L2 => "LeftTrigger",
            Position::R2 => "RightTrigger",
            Position::L3 => "LeftStick",
            Position::R3 => "RightStick",
            Position::Select => "Select",
            Position::Start => "Start",
        }
    }

    /// The button as a gamepad presents it: L2 and R2 are triggers.
    fn input(self) -> GamepadInput {
        match self {
            Position::L2 | Position::R2 => GamepadInput::Trigger(self.name()),
            _ => self.button(),
        }
    }

    fn button(self) -> GamepadInput {
        GamepadInput::Button(self.name())
    }
}

/// The button games see for each button of a controller, by [`Position`];
/// none for a button that does nothing in the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameButtons([Option<Position>; Position::ALL.len()]);

impl Default for GameButtons {
    /// Every button is seen as itself.
    fn default() -> Self {
        GameButtons(Position::ALL.map(Some))
    }
}

impl GameButtons {
    /// Reads the array of `hearth_shell_v1.set_game_buttons`: one
    /// `game_button` per position, whose last value is no button.
    pub fn from_values(values: &[u32]) -> Option<GameButtons> {
        let values: [u32; Position::ALL.len()] = values.try_into().ok()?;
        let in_range = |&value: &u32| value as usize <= Position::ALL.len();
        values
            .iter()
            .all(in_range)
            .then(|| GameButtons(values.map(|value| Position::ALL.get(value as usize).copied())))
    }

    /// The buttons games see as another, or not at all.
    fn moved(&self) -> impl Iterator<Item = (Position, Option<Position>)> {
        Position::ALL
            .into_iter()
            .zip(self.0)
            .filter(|&(button, seen)| seen != Some(button))
    }

    /// InputPlumber's mappings of the buttons that move. A controller may
    /// report L2 and R2 as triggers, as buttons or as both, so each form has
    /// its own mapping, to the same form where the target has it.
    fn mappings(&self) -> Vec<Value> {
        let mut mappings = Vec::new();
        for (button, seen) in self.moved() {
            mappings.push(mapping(button.input(), seen.map(Position::input)));
            if button.input() != button.button() {
                mappings.push(mapping(button.button(), seen.map(Position::button)));
            }
        }
        mappings
    }
}

/// An input of a gamepad, as InputPlumber's device profiles name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GamepadInput {
    Button(&'static str),
    Trigger(&'static str),
}

impl GamepadInput {
    /// The event of a device profile that stands for the input.
    fn event(self) -> Value {
        let input = match self {
            GamepadInput::Button(name) => map([("button", name.into())]),
            GamepadInput::Trigger(name) => map([("trigger", map([("name", name.into())]))]),
        };
        map([("gamepad", input)])
    }
}

/// How fast a stick pushed all the way moves the pointer, in the units of
/// [`crate::input::pointer`] per second.
const POINTER_SPEED: u64 = 1200;

/// InputPlumber's mappings of a controller that moves a pointer: the left
/// stick, the button at `confirm` for a left click, and the left face button,
/// `context` in the interface, for a right click.
fn pointer_mappings(confirm: ConfirmPlace) -> Vec<Value> {
    let confirm = match confirm {
        ConfirmPlace::Bottom => Position::South,
        ConfirmPlace::Right => Position::East,
    };
    let stick = map([("axis", map([("name", "LeftStick".into())]))]);
    let motion = map([("motion", map([("speed_pps", POINTER_SPEED.into())]))]);
    let click = |button: Position, click: &str| {
        let click = map([("button", click.into())]);
        raw_mapping(button.input().event(), Some(map([("mouse", click)])))
    };
    vec![
        raw_mapping(map([("gamepad", stick)]), Some(map([("mouse", motion)]))),
        click(confirm, "Left"),
        click(Position::West, "Right"),
    ]
}

/// The name of the mappings that are for the program in front.
const MAPPING_NAME: &str = "In programs";

/// The mapping of a device profile that turns `from` into `to`, or into
/// nothing.
fn mapping(from: GamepadInput, to: Option<GamepadInput>) -> Value {
    raw_mapping(from.event(), to.map(GamepadInput::event))
}

fn raw_mapping(from: Value, to: Option<Value>) -> Value {
    map([
        ("name", MAPPING_NAME.into()),
        ("source_event", from),
        ("target_events", to.into_iter().collect()),
    ])
}

fn map<const N: usize>(entries: [(&str, Value); N]) -> Value {
    let entries = entries.map(|(key, value)| (key.into(), value));
    Value::Mapping(Mapping::from_iter(entries))
}

/// Ends the name of a profile that holds mappings for the program in front.
const PROGRAM_SUFFIX: &str = " (in programs)";

/// Whether the profile named `name` holds mappings for the program in front.
pub fn is_program_profile(name: &str) -> bool {
    name.ends_with(PROGRAM_SUFFIX)
}

/// What a controller does in the program in front.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// It is a gamepad with these buttons.
    Gamepad(GameButtons),
    /// It moves the pointer, and its button at this place clicks.
    Pointer(ConfirmPlace),
}

impl Default for Layout {
    /// A gamepad whose buttons are all seen as themselves.
    fn default() -> Self {
        Layout::Gamepad(GameButtons::default())
    }
}

/// The device profile InputPlumber gave a controller, without the mappings for
/// the program in front.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    #[serde(flatten)]
    rest: Mapping,
    name: String,
    mapping: Vec<Value>,
}

impl Profile {
    /// Reads a profile; the mappings for a program that an earlier compositor
    /// left in it are taken out.
    pub fn parse(yaml: &str) -> yaml_serde::Result<Profile> {
        let mut profile: Profile = yaml_serde::from_str(yaml)?;
        if let Some(name) = profile.name.strip_suffix(PROGRAM_SUFFIX) {
            profile.name = name.to_owned();
        }
        profile
            .mapping
            .retain(|mapping| mapping.get("name").and_then(Value::as_str) != Some(MAPPING_NAME));
        Ok(profile)
    }

    /// The profile under which the controller does what `layout` says.
    pub fn with_layout(&self, layout: Layout) -> yaml_serde::Result<String> {
        let mappings = match layout {
            Layout::Gamepad(buttons) => buttons.mappings(),
            Layout::Pointer(confirm) => pointer_mappings(confirm),
        };
        if mappings.is_empty() {
            return yaml_serde::to_string(self);
        }
        let mut profile = self.clone();
        profile.name.push_str(PROGRAM_SUFFIX);
        profile.mapping.extend(mappings);
        yaml_serde::to_string(&profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "\
version: 1
kind: DeviceProfile
name: Default
mapping:
- name: LeftTop
  source_event:
    gamepad:
      button: LeftTop
  target_events:
  - gamepad:
      button: LeftPaddle1
- name: QuickAccess
  source_event:
    gamepad:
      button: QuickAccess
  target_events:
  - dbus: ui_quick
";

    /// `game_button.none`.
    const NONE: u32 = 12;

    fn buttons(changes: &[(usize, u32)]) -> GameButtons {
        let mut values: Vec<u32> = (0..12).collect();
        for &(button, seen) in changes {
            values[button] = seen;
        }
        match GameButtons::from_values(&values) {
            Some(buttons) => buttons,
            None => panic!("{values:?} refused"),
        }
    }

    fn base() -> Profile {
        match Profile::parse(BASE) {
            Ok(profile) => profile,
            Err(error) => panic!("base profile refused: {error}"),
        }
    }

    fn written(layout: Layout) -> String {
        match base().with_layout(layout) {
            Ok(yaml) => yaml,
            Err(error) => panic!("profile not written: {error}"),
        }
    }

    #[test]
    fn values_out_of_range_or_missing_are_refused() {
        let every_button: Vec<u32> = (0..12).collect();
        assert_eq!(
            GameButtons::from_values(&every_button),
            Some(GameButtons::default())
        );
        assert_eq!(GameButtons::from_values(&every_button[1..]), None);
        assert_eq!(GameButtons::from_values(&[NONE + 1; 12]), None);
        assert_eq!(
            GameButtons::from_values(&[NONE; 12]),
            Some(GameButtons([None; 12]))
        );
    }

    #[test]
    fn buttons_in_place_leave_the_profile_as_it_was() {
        assert_eq!(written(Layout::default()), BASE);
    }

    #[test]
    fn a_moved_button_is_one_mapping_after_those_of_the_profile() {
        let expected = format!(
            "{}{}",
            BASE.replace("Default", "Default (in programs)"),
            "\
- name: In programs
  source_event:
    gamepad:
      button: South
  target_events:
  - gamepad:
      button: East
"
        );
        assert_eq!(written(Layout::Gamepad(buttons(&[(0, 1)]))), expected);
    }

    #[test]
    fn a_button_that_does_nothing_becomes_no_event() {
        assert!(written(Layout::Gamepad(buttons(&[(3, NONE)]))).ends_with(
            "\
      button: North
  target_events: []
"
        ));
    }

    #[test]
    fn the_left_and_top_buttons_have_the_names_of_the_xbox_marks() {
        use GamepadInput::Button;
        assert_eq!(
            buttons(&[(2, 3), (3, 2)]).mappings(),
            [
                mapping(Button("West"), Some(Button("North"))),
                mapping(Button("North"), Some(Button("West"))),
            ]
        );
    }

    #[test]
    fn a_trigger_moves_in_both_forms_a_controller_reports_it_in() {
        use GamepadInput::{Button, Trigger};
        assert_eq!(
            buttons(&[(6, 7)]).mappings(),
            [
                mapping(Trigger("LeftTrigger"), Some(Trigger("RightTrigger"))),
                mapping(Button("LeftTrigger"), Some(Button("RightTrigger"))),
            ]
        );
        assert_eq!(
            buttons(&[(6, 0)]).mappings(),
            [
                mapping(Trigger("LeftTrigger"), Some(Button("South"))),
                mapping(Button("LeftTrigger"), Some(Button("South"))),
            ]
        );
        assert_eq!(
            buttons(&[(0, 6)]).mappings(),
            [mapping(Button("South"), Some(Trigger("LeftTrigger")))]
        );
    }

    #[test]
    fn a_pointer_follows_the_left_stick_and_the_button_that_confirms() {
        for (confirm, button) in [
            (ConfirmPlace::Bottom, "South"),
            (ConfirmPlace::Right, "East"),
        ] {
            let expected = format!(
                "{}\
- name: In programs
  source_event:
    gamepad:
      axis:
        name: LeftStick
  target_events:
  - mouse:
      motion:
        speed_pps: 1200
- name: In programs
  source_event:
    gamepad:
      button: {button}
  target_events:
  - mouse:
      button: Left
- name: In programs
  source_event:
    gamepad:
      button: North
  target_events:
  - mouse:
      button: Right
",
                BASE.replace("Default", "Default (in programs)")
            );
            assert_eq!(written(Layout::Pointer(confirm)), expected);
        }
    }

    #[test]
    fn the_mappings_left_by_an_earlier_compositor_are_taken_out() {
        assert!(is_program_profile("Default (in programs)"));
        assert!(!is_program_profile("Default"));
        for layout in [
            Layout::Gamepad(buttons(&[(0, 1), (1, 0)])),
            Layout::Pointer(ConfirmPlace::Bottom),
        ] {
            match Profile::parse(&written(layout)) {
                Ok(profile) => assert_eq!(profile, base()),
                Err(error) => panic!("profile refused: {error}"),
            }
        }
    }
}
