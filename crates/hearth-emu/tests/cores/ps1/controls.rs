//! What the players hold and feel, with a game that shows what their
//! controllers answer ([`pads`]), and what they see before a game starts.

use anyhow::ensure;
use evdev::{AbsoluteAxisCode, EventType, InputEvent, KeyCode};

use crate::console::{Console, PUSHED, TRIGGER_MAX};
use crate::game::{self, Television};
use crate::pads::{self, ANSWER, Knows, PLAYERS};
use crate::{SERIAL, close};

/// Frames for the first picture of a game: the drive starts, the BIOS reads the
/// disc, and one of the games writes to its memory card.
const START_FRAMES: usize = 360;
/// Frames for a change of a controller to reach the game's picture, which it
/// draws while the core puts it out.
const REACTION_FRAMES: usize = 6;

/// What the controllers answer first: their type and the size of the answer.
const DIGITAL: u8 = 0x41;
const ANALOG: u8 = 0x73;

/// A control of the player's controller, moved.
#[derive(Clone, Copy, Debug)]
enum Control {
    Key(KeyCode),
    /// An axis moved to a value; at rest it is 0.
    Axis(AbsoluteAxisCode, i32),
}

impl Control {
    fn event(self, held: bool) -> InputEvent {
        match self {
            Control::Key(key) => InputEvent::new(EventType::KEY.0, key.code(), held.into()),
            Control::Axis(axis, value) => {
                InputEvent::new(EventType::ABSOLUTE.0, axis.0, if held { value } else { 0 })
            }
        }
    }
}

const SELECT: Control = Control::Key(KeyCode::BTN_SELECT);
const L1: Control = Control::Key(KeyCode::BTN_TL);
const R1: Control = Control::Key(KeyCode::BTN_TR);
const SOUTH: Control = Control::Key(KeyCode::BTN_SOUTH);

/// Every button of the player's controller, and its bit in the two bytes the
/// game reads.
const BUTTONS: [(Control, u16); 16] = [
    (SELECT, 0),
    (Control::Key(KeyCode::BTN_THUMBL), 1),
    (Control::Key(KeyCode::BTN_THUMBR), 2),
    (Control::Key(KeyCode::BTN_START), 3),
    (Control::Axis(AbsoluteAxisCode::ABS_HAT0Y, -1), UP),
    (Control::Axis(AbsoluteAxisCode::ABS_HAT0X, 1), RIGHT),
    (Control::Axis(AbsoluteAxisCode::ABS_HAT0Y, 1), DOWN),
    (Control::Axis(AbsoluteAxisCode::ABS_HAT0X, -1), LEFT),
    (Control::Axis(AbsoluteAxisCode::ABS_Z, TRIGGER_MAX), 8),
    (Control::Axis(AbsoluteAxisCode::ABS_RZ, TRIGGER_MAX), 9),
    (L1, 10),
    (R1, 11),
    (Control::Key(KeyCode::BTN_NORTH), 12),
    (Control::Key(KeyCode::BTN_EAST), 13),
    (SOUTH, 14),
    (Control::Key(KeyCode::BTN_WEST), 15),
];
const UP: u16 = 4;
const RIGHT: u16 = 5;
const DOWN: u16 = 6;
const LEFT: u16 = 7;

/// The sticks: the axis and its byte in the answer.
const AXES: [(AbsoluteAxisCode, usize); 4] = [
    (AbsoluteAxisCode::ABS_RX, 4),
    (AbsoluteAxisCode::ABS_RY, 5),
    (AbsoluteAxisCode::ABS_X, 6),
    (AbsoluteAxisCode::ABS_Y, 7),
];

/// What the game reads of one controller.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Answer([u8; ANSWER]);

impl Answer {
    fn kind(self) -> u8 {
        self.0[0]
    }

    /// The buttons held, one bit each.
    fn buttons(self) -> u16 {
        !u16::from_le_bytes([self.0[2], self.0[3]])
    }
}

struct Running(Console);

impl Running {
    fn start(knows: Knows) -> anyhow::Result<Running> {
        let mut console = Console::load(&pads::disc(knows)?, PLAYERS)?;
        console.run(START_FRAMES);
        ensure!(
            close(console.players.picture.pixel((4, 16)), pads::BACKGROUND),
            "the game has not started"
        );
        Ok(Running(console))
    }

    fn answer(&self, player: usize) -> anyhow::Result<Answer> {
        let mut answer = [0; ANSWER];
        for (byte, value) in answer.iter_mut().enumerate() {
            for bit in 0..8 {
                let square = pads::square(player, byte, bit);
                let colour = self.0.players.picture.pixel(square);
                if close(colour, pads::SET) {
                    *value |= 1 << bit;
                } else {
                    ensure!(
                        close(colour, pads::CLEAR),
                        "bit {bit} of byte {byte} of player {} is {colour:?}",
                        player + 1
                    );
                }
            }
        }
        Ok(Answer(answer))
    }

    /// Holds or releases `controls` for `player`.
    fn hold(&mut self, player: usize, controls: &[Control], held: bool) {
        for control in controls {
            self.0.players.pads[player].apply(control.event(held));
        }
        self.0.run(REACTION_FRAMES);
    }

    /// Checks that each button presses its own in the game, for its player.
    fn check_buttons(&mut self) -> anyhow::Result<()> {
        for player in 0..PLAYERS {
            for (control, bit) in BUTTONS {
                self.hold(player, &[control], true);
                for reader in 0..PLAYERS {
                    let expected = if reader == player { 1 << bit } else { 0 };
                    let seen = self.answer(reader)?.buttons();
                    ensure!(
                        seen == expected,
                        "{control:?} of player {}: player {} holds {seen:#06x}, not {expected:#06x}",
                        player + 1,
                        reader + 1
                    );
                }
                self.hold(player, &[control], false);
                let left = self.answer(player)?.buttons();
                ensure!(left == 0, "{control:?} is stuck: {left:#06x}");
            }
        }
        Ok(())
    }

    /// Checks that no buttons held together change the controller's type: the
    /// core has a combination that does, which the manifest disables.
    fn check_combination(&mut self) -> anyhow::Result<()> {
        let kind = self.answer(0)?.kind();
        self.hold(0, &[L1, R1, SELECT], true);
        let seen = self.answer(0)?.kind();
        ensure!(
            seen == kind,
            "L1, R1 and select: {kind:#04x} to {seen:#04x}"
        );
        self.hold(0, &[L1, R1, SELECT], false);
        Ok(())
    }
}

#[test]
fn a_game_for_the_digital_pad_sees_one() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut game = Running::start(Knows::DigitalPad)?;
    for player in 0..PLAYERS {
        let answer = game.answer(player)?;
        ensure!(
            answer.kind() == DIGITAL && answer.buttons() == 0,
            "player {}: {answer:02x?}",
            player + 1
        );
        for (axis, value, bit) in [
            (AbsoluteAxisCode::ABS_Y, -PUSHED, UP),
            (AbsoluteAxisCode::ABS_X, PUSHED, RIGHT),
            (AbsoluteAxisCode::ABS_Y, PUSHED, DOWN),
            (AbsoluteAxisCode::ABS_X, -PUSHED, LEFT),
        ] {
            let stick = [Control::Axis(axis, value)];
            game.hold(player, &stick, true);
            let seen = game.answer(player)?.buttons();
            ensure!(seen == 1 << bit, "{stick:?} presses {seen:#06x}");
            game.hold(player, &stick, false);
        }
    }
    game.check_buttons()?;
    game.check_combination()
}

#[test]
fn a_game_for_the_analog_controller_reads_its_sticks() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut game = Running::start(Knows::AnalogController)?;
    for player in 0..PLAYERS {
        let rest = game.answer(player)?;
        ensure!(
            rest.kind() == ANALOG && rest.buttons() == 0,
            "player {}: {rest:02x?}",
            player + 1
        );
        for (axis, byte) in AXES {
            ensure!(rest.0[byte].abs_diff(0x80) <= 1, "at rest: {rest:02x?}");
            for (value, expected) in [(-PUSHED, 0x00), (PUSHED, 0xFF)] {
                let stick = [Control::Axis(axis, value)];
                game.hold(player, &stick, true);
                let mut moved = rest;
                moved.0[byte] = expected;
                let seen = game.answer(player)?;
                ensure!(
                    seen == moved,
                    "{stick:?} of player {}: {seen:02x?}, not {moved:02x?}",
                    player + 1
                );
                game.hold(player, &stick, false);
            }
        }
    }
    game.check_buttons()?;
    game.check_combination()
}

#[test]
fn a_game_for_the_analog_controller_runs_its_motors() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut game = Running::start(Knows::AnalogController)?;
    let left = [Control::Axis(AbsoluteAxisCode::ABS_RX, -PUSHED)];
    let right = [Control::Axis(AbsoluteAxisCode::ABS_RX, PUSHED)];
    for player in 0..PLAYERS {
        game.hold(player, &left, true);
    }
    let still = vec![(0, 0); PLAYERS];
    ensure!(game.0.players.motors == still, "motors run at rest");
    for player in 0..PLAYERS {
        let mut expected = still.clone();
        game.hold(player, &[SOUTH], true);
        expected[player] = (0, u16::MAX);
        ensure!(
            game.0.players.motors == expected,
            "small motor of player {}: {:?}",
            player + 1,
            game.0.players.motors
        );
        game.hold(player, &[SOUTH], false);
        game.hold(player, &right, true);
        expected[player] = (u16::MAX, 0);
        ensure!(
            game.0.players.motors == expected,
            "large motor of player {}: {:?}",
            player + 1,
            game.0.players.motors
        );
        game.hold(player, &left, true);
        ensure!(game.0.players.motors == still, "a motor does not stop");
    }
    Ok(())
}

#[test]
fn nothing_of_the_bios_is_seen_or_heard_before_the_game() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut console = Console::load(&game::disc(Television::Ntsc)?, 1)?;
    let started = (0..START_FRAMES).find(|_| {
        console.run(1);
        !console.players.picture.is_black() || console.players.heard
    });
    ensure!(started.is_some(), "no picture in {START_FRAMES} frames");
    let picture = &console.players.picture;
    ensure!(
        close(picture.pixel((4, 16)), game::FIRST),
        "the first picture, of frame {started:?}, is not the game's: {:?}",
        picture.pixel((4, 16))
    );
    Ok(())
}
