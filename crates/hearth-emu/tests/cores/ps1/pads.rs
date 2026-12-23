//! A PlayStation game that talks to the controllers itself, as games do for
//! what the BIOS does not offer: the sticks and the motors of the analog
//! controller.
//!
//! It shows forever what each controller answers, one row of eight squares per
//! byte, the lowest bit first: the controller's type, a constant, the buttons
//! as two bytes in which 0 means pressed, then the right and the left stick,
//! each as X and Y. The cross button runs the small motor of the controller
//! that is held, and its right stick sets the strength of the large one, from
//! left to right.

use hearth_test_ps1::disc::{Disc, LOAD_ADDRESS};
use hearth_test_ps1::game::{
    self, BLACK, GPU_DISPLAY_ON, IO, Rgb, Television, WHITE, bgr, gpu_control, pair,
};
use hearth_test_ps1::mips::{
    A0, A1, A2, Assembler, Label, S0, S1, S2, S3, S4, S5, T0, T1, T2, V0, ZERO,
};

/// What the game knows of the console's controllers.
#[derive(Clone, Copy)]
pub enum Knows {
    /// The first controller only, which has no stick.
    DigitalPad,
    /// The analog controller, which it switches to its analog mode.
    AnalogController,
}

/// What the game shows while it runs, around the squares.
pub const BACKGROUND: Rgb = [0x00, 0x00, 0xFF];
/// The value of a bit.
pub const CLEAR: Rgb = BLACK;
pub const SET: Rgb = WHITE;

/// Bytes a controller answers after the one that selects it.
pub const ANSWER: usize = 8;
pub const PLAYERS: usize = 2;

/// The first square, in the coordinates of the frame buffer.
const SQUARES_AT: (u32, u32) = (32, 32);
const COLUMN: u32 = 16;
const ROW: u32 = 11;
const SQUARE: u32 = 8;

/// The centre of the square of a bit of what player `player`'s controller
/// answers.
pub fn square(player: usize, byte: usize, bit: usize) -> (u32, u32) {
    let (x, y) = SQUARES_AT;
    (
        x + bit as u32 * COLUMN + SQUARE / 2,
        y + (player * ANSWER + byte) as u32 * ROW + SQUARE / 2,
    )
}

/// The disc of the game.
pub fn disc(knows: Knows) -> anyhow::Result<Disc> {
    let program = program(knows)?;
    Ok(Disc::new(Television::Ntsc.executable(), &program))
}

/// Registers of the controller port, as offsets from [`IO`].
const DATA: i16 = 0x40;
const STATUS: i16 = 0x44;
const MODE: i16 = 0x48;
const CONTROL: i16 = 0x4A;
const BAUD_RATE: i16 = 0x4E;
/// Of the status: a byte came.
const RECEIVED: u16 = 0x02;

/// The bytes that put an analog controller in its analog mode and map the
/// motors to the first two bytes after a poll's command: enter the
/// configuration, analog mode, motors, leave the configuration.
const CONFIGURATION: [[u8; ANSWER]; 4] = [
    [0x43, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00],
    [0x44, 0x00, 0x01, 0x02, 0x00, 0x00, 0x00, 0x00],
    [0x4D, 0x00, 0x00, 0x01, 0xFF, 0xFF, 0xFF, 0xFF],
    [0x43, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
];
/// The command that reads a controller; bytes 2 and 3 drive the motors.
const POLL: [u8; ANSWER] = [0x42, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];

/// The program keeps every byte it exchanges in 16 bits.
fn bytes(a: &mut Assembler, bytes: [u8; ANSWER]) -> Label {
    a.data(&bytes.map(|byte| [byte, 0]).concat())
}

fn offset(byte: usize) -> i16 {
    2 * byte as i16
}

fn program(knows: Knows) -> anyhow::Result<Vec<u8>> {
    let mut a = Assembler::new(LOAD_ADDRESS);
    let main = a.label();
    a.j(main);
    let configuration = CONFIGURATION.map(|command| bytes(&mut a, command));
    let polls = [POLL; PLAYERS].map(|command| bytes(&mut a, command));
    // One after the other: the squares are drawn from them in one pass.
    let answers = [[0xFF; ANSWER]; PLAYERS].map(|answer| bytes(&mut a, answer));
    let ignored = bytes(&mut a, [0; ANSWER]);
    let rectangle = game::rectangle(&mut a);
    let exchange = exchange(&mut a);

    a.bind(main);
    a.li(S0, IO);
    game::set_up_picture(&mut a, Television::Ntsc);
    a.li(A0, bgr(BACKGROUND));
    a.li(A1, pair(0, 0));
    a.li(A2, pair(game::WIDTH, Television::Ntsc.lines()));
    a.jal(rectangle);
    gpu_control(&mut a, GPU_DISPLAY_ON);

    for (register, value) in [(MODE, 0x0D), (BAUD_RATE, 0x88)] {
        a.li(T0, value);
        a.sh(T0, register, S0);
    }
    if let Knows::AnalogController = knows {
        for player in 0..PLAYERS {
            for command in configuration {
                send(&mut a, exchange, player, command, ignored);
            }
        }
    }
    let every_time = a.here();
    for player in 0..PLAYERS {
        send(&mut a, exchange, player, polls[player], answers[player]);
        set_motors(&mut a, answers[player], polls[player]);
    }
    show(&mut a, answers[0], rectangle);
    a.j(every_time);
    a.assemble()
}

/// Lets some time pass, about 3 cycles per turn.
fn pause(a: &mut Assembler, turns: u32) {
    a.li(T0, turns);
    let again = a.here();
    a.addiu(T0, T0, -1);
    a.bne(T0, ZERO, again);
}

/// A routine that sends the byte `A0` and leaves the one that comes in `V0`,
/// once the controller is ready for the next.
fn exchange(a: &mut Assembler) -> Label {
    let entry = a.here();
    a.sh(A0, DATA, S0);
    let wait = a.here();
    a.lhu(T0, STATUS, S0);
    a.andi(T0, T0, RECEIVED);
    a.beq(T0, ZERO, wait);
    a.lhu(V0, DATA, S0);
    a.andi(V0, V0, 0xFF);
    pause(a, 0x100);
    a.ret();
    entry
}

/// Sends `command` to a player's controller and keeps its answer.
fn send(a: &mut Assembler, exchange: Label, player: usize, command: Label, answer: Label) {
    // Transmits to the port's controller.
    a.li(T0, 0x1003 | (player as u32) << 13);
    a.sh(T0, CONTROL, S0);
    pause(a, 0x100);
    a.li(A0, 0x01); // a controller, not a memory card
    a.jal(exchange);
    a.la(S2, command);
    a.la(S3, answer);
    a.li(S4, ANSWER as u32);
    let next = a.here();
    a.lhu(A0, 0, S2);
    a.jal(exchange);
    a.sh(V0, 0, S3);
    a.addiu(S2, S2, 2);
    a.addiu(S3, S3, 2);
    a.addiu(S4, S4, -1);
    a.bne(S4, ZERO, next);
    a.sh(ZERO, CONTROL, S0);
    pause(a, 0x100);
}

/// Sets the motors of the next poll from the last answer.
fn set_motors(a: &mut Assembler, answer: Label, poll: Label) {
    a.la(T2, answer);
    a.lhu(A0, offset(3), T2);
    a.lhu(A1, offset(4), T2);
    a.la(T2, poll);
    a.sh(A1, offset(3), T2);
    let pressed = a.label();
    a.andi(A0, A0, 0x40); // cross
    a.li(T1, 1);
    a.beq(A0, ZERO, pressed);
    a.li(T1, 0);
    a.bind(pressed);
    a.sh(T1, offset(2), T2);
}

/// Draws the squares of every answer.
fn show(a: &mut Assembler, answers: Label, rectangle: Label) {
    let (x, y) = SQUARES_AT;
    a.la(S1, answers);
    a.li(S3, pair(x, y));
    a.li(S5, (PLAYERS * ANSWER) as u32);
    let row = a.here();
    a.lhu(S2, 0, S1);
    a.li(S4, 8);
    let next = a.here();
    let clear = a.label();
    a.andi(T0, S2, 1);
    a.li(A0, bgr(CLEAR));
    a.beq(T0, ZERO, clear);
    a.li(A0, bgr(SET));
    a.bind(clear);
    a.move_(A1, S3);
    a.li(A2, pair(SQUARE, SQUARE));
    a.jal(rectangle);
    a.srl(S2, S2, 1);
    a.addiu(S3, S3, COLUMN as i16);
    a.addiu(S4, S4, -1);
    a.bne(S4, ZERO, next);
    a.addiu(S1, S1, 2);
    a.li(T0, pair(0, ROW) - 8 * COLUMN);
    a.addu(S3, S3, T0);
    a.addiu(S5, S5, -1);
    a.bne(S5, ZERO, row);
}
