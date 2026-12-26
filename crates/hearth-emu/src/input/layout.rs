//! Which button of the player's controller is which button of the core's.
//!
//! A core puts the buttons of its console on a RetroPad, the controller
//! libretro defines, not always where a player looks for them. The engine
//! manifest says where they go on the player's controller.

use std::str::FromStr;

use clap::ValueEnum;

/// RetroPad button ids: the bit positions of `RETRO_DEVICE_ID_JOYPAD_*`.
pub mod id {
    pub const B: u16 = 0;
    pub const Y: u16 = 1;
    pub const SELECT: u16 = 2;
    pub const START: u16 = 3;
    pub const UP: u16 = 4;
    pub const DOWN: u16 = 5;
    pub const LEFT: u16 = 6;
    pub const RIGHT: u16 = 7;
    pub const A: u16 = 8;
    pub const X: u16 = 9;
    pub const L: u16 = 10;
    pub const R: u16 = 11;
    pub const L2: u16 = 12;
    pub const R2: u16 = 13;
    pub const L3: u16 = 14;
    pub const R3: u16 = 15;
}

const BUTTONS: usize = 16;

/// The buttons a layout can move: the position on the player's controller,
/// and the RetroPad button of that position, by name and id.
const MOVABLE: [(&str, &str, u16); 12] = [
    ("south", "b", id::B),
    ("east", "a", id::A),
    ("west", "y", id::Y),
    ("north", "x", id::X),
    ("l1", "l", id::L),
    ("r1", "r", id::R),
    ("l2", "l2", id::L2),
    ("r2", "r2", id::R2),
    ("l3", "l3", id::L3),
    ("r3", "r3", id::R3),
    ("select", "select", id::SELECT),
    ("start", "start", id::START),
];

/// What a button does nothing with, in place of a RetroPad button.
const NONE: &str = "none";

/// A button of the player's controller, by its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position(u16);

impl Position {
    pub const R3: Position = Position(id::R3);

    /// The position as a mask of [`Pad::held`](super::pad::Pad::held).
    pub fn mask(self) -> u16 {
        1 << self.0
    }
}

impl FromStr for Position {
    type Err = String;

    fn from_str(name: &str) -> Result<Position, String> {
        MOVABLE
            .iter()
            .find(|(position, _, _)| *position == name)
            .map(|&(_, _, id)| Position(id))
            .ok_or_else(|| format!("no button is at \"{name}\""))
    }
}

/// A button of the player's controller and the RetroPad button it presses, if
/// any: `--button <position>=<RetroPad button>`, or `<position>=none`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button {
    position: Position,
    presses: Option<u16>,
}

impl Button {
    /// The button at `position`, pressing none of the RetroPad's.
    pub fn unused(position: Position) -> Button {
        Button {
            position,
            presses: None,
        }
    }
}

impl FromStr for Button {
    type Err = String;

    fn from_str(argument: &str) -> Result<Button, String> {
        let (position, retropad) = argument
            .split_once('=')
            .ok_or("expected <position>=<RetroPad button>")?;
        Ok(Button {
            position: position.parse()?,
            presses: if retropad == NONE {
                None
            } else {
                Some(
                    MOVABLE
                        .iter()
                        .find(|(_, name, _)| *name == retropad)
                        .map(|&(_, _, id)| id)
                        .ok_or_else(|| format!("the RetroPad has no button \"{retropad}\""))?,
                )
            },
        })
    }
}

/// A stick of the player's controller, by its side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Side {
    Left,
    Right,
}

/// How the player's controller drives the RetroPad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// For each position, as the id of its RetroPad button, the mask of what it
    /// presses.
    presses: [u16; BUTTONS],
    /// The stick that also moves the D-pad, for the consoles whose controller
    /// lacks it.
    pub dpad_stick: Option<Side>,
}

impl Default for Layout {
    /// Every button presses the RetroPad button of its position.
    fn default() -> Layout {
        Layout::new(&[], None)
    }
}

impl Layout {
    /// The default layout with `buttons` moved; of two for the same position,
    /// the last wins.
    pub fn new(buttons: &[Button], dpad_stick: Option<Side>) -> Layout {
        let mut presses = std::array::from_fn(|id| 1 << id);
        for button in buttons {
            presses[usize::from(button.position.0)] = button.presses.map_or(0, |id| 1 << id);
        }
        Layout {
            presses,
            dpad_stick,
        }
    }

    /// The RetroPad buttons that the held positions press. Both are masks of
    /// RetroPad ids.
    pub fn buttons(&self, held: u16) -> u16 {
        self.presses
            .iter()
            .enumerate()
            .filter(|(position, _)| held >> position & 1 == 1)
            .fold(0, |buttons, (_, &pressed)| buttons | pressed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retropad_ids_match_libretro() {
        assert_eq!(
            [
                id::B,
                id::Y,
                id::SELECT,
                id::START,
                id::UP,
                id::DOWN,
                id::LEFT,
                id::RIGHT,
                id::A,
                id::X,
                id::L,
                id::R,
                id::L2,
                id::R2,
                id::L3,
                id::R3
            ],
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]
        );
    }

    #[test]
    fn a_button_names_a_position_and_a_retropad_button() {
        assert_eq!(
            "west=b".parse(),
            Ok(Button {
                position: Position(id::Y),
                presses: Some(id::B)
            })
        );
        for wrong in ["west", "west=", "=b", "left=b", "west=c", "b=west"] {
            assert!(wrong.parse::<Button>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_default_layout_changes_nothing() {
        for held in [0, 1, 0x8001, u16::MAX] {
            assert_eq!(Layout::default().buttons(held), held);
        }
    }

    #[test]
    fn moved_buttons_press_what_the_layout_says() -> Result<(), String> {
        let buttons = ["west=b".parse()?, "south=y".parse()?, "south=a".parse()?];
        let layout = Layout::new(&buttons, None);
        let unused = Layout::new(&["west=none".parse()?], None);
        assert_eq!(unused.buttons(1 << id::Y | 1 << id::B), 1 << id::B);
        assert_eq!(layout.buttons(1 << id::Y), 1 << id::B);
        assert_eq!(layout.buttons(1 << id::B), 1 << id::A, "the last wins");
        assert_eq!(
            layout.buttons(1 << id::B | 1 << id::A),
            1 << id::A,
            "two positions may press the same button"
        );
        assert_eq!(layout.buttons(1 << id::UP), 1 << id::UP);
        Ok(())
    }
}
