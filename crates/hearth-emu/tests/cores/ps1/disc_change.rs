//! A game of two discs. Its program fills the picture with the colour written on the disc
//! in the drive, shows when the lid is open, and reads the disc again once it closes.

use std::time::Duration;

use anyhow::{Context, ensure};
use hearth_engine::DiscStatus;

use crate::console::Console;
use crate::disc::{DATA, Disc, EXECUTABLE, LOAD_ADDRESS};
use crate::discs::{self, Changer, Set};
use crate::game::{self, Rgb, Television};
use crate::libretro::Memory;
use crate::mips::{A0, A1, A2, Assembler, Label, S0, S2, T0, T1, V0, ZERO};
use crate::{SERIAL, close};

/// The colours of the discs, and the one of the open lid.
const COLOURS: [Rgb; 2] = [game::FIRST, game::AGAIN];
const OPEN: Rgb = [0x00, 0x00, 0xFF];

/// Frames for the drive to start and to read the disc.
const READ_FRAMES: usize = 360;
/// A frame of the console, and those that the lid stays open for.
const FRAME: Duration = Duration::from_nanos(16_683_350);
const LID_FRAMES: usize = 180;

/// The registers of the drive: which of its banks the others are, then those the program
/// uses, of bank 0 except the interrupt flags, of bank 1.
const BANK: i16 = 0x800;
const COMMAND: i16 = 0x801;
const ANSWER: i16 = 0x801;
const PARAMETER: i16 = 0x802;
const DATA_BYTE: i16 = 0x802;
const REQUEST: i16 = 0x803;
const FLAGS: i16 = 0x803;
/// The interrupts the processor takes: none, since the program asks for the flags.
const INTERRUPT_MASK: i16 = 0x074;

const GET_STATUS: u32 = 0x01;
const SET_LOCATION: u32 = 0x02;
const READ: u32 = 0x06;
const SET_MODE: u32 = 0x0E;

/// The answers of the drive: a sector is there, or a command is taken.
const SECTOR: u32 = 1;
const TAKEN: u32 = 3;
/// The bit of the status that says that the lid is, or was, open.
const LID: u16 = 0x10;
/// The most answers that may still come when the program starts to read: to the last
/// command, and for the lid.
const LATE_ANSWERS: usize = 3;

/// The sector with the colour, after the header and the one sector of the program: minutes,
/// seconds and frames in decimal digits, the disc starting at two seconds.
const COLOUR_AT: [u32; 3] = {
    assert!(EXECUTABLE == 22);
    [0x00, 0x02, 0x24]
};

/// A disc, whose executable has another name on each as with the discs of real games.
fn disc(name: &str, colour: Rgb) -> anyhow::Result<Disc> {
    let mut data = program()?;
    ensure!(data.len() <= DATA, "the program takes more than a sector");
    data.resize(DATA, 0);
    data.extend(game::bgr(colour).to_le_bytes());
    Ok(Disc::new(name, &data))
}

fn program() -> anyhow::Result<Vec<u8>> {
    let mut a = Assembler::new(LOAD_ADDRESS);
    let main = a.label();
    a.j(main);
    let colour = a.data(&[0; 4]);
    let rectangle = game::rectangle(&mut a);
    let answer = answer(&mut a);

    a.bind(main);
    a.li(S0, game::IO);
    a.sw(ZERO, INTERRUPT_MASK, S0);
    game::set_up_picture(&mut a, Television::Ntsc);
    game::gpu_control(&mut a, game::GPU_DISPLAY_ON);

    // Again until the drive has started.
    let read = a.here();
    for _ in 0..LATE_ANSWERS {
        drop_answer(&mut a);
    }
    for (number, parameters) in [
        (SET_MODE, &[0][..]),
        (SET_LOCATION, &COLOUR_AT),
        (READ, &[]),
    ] {
        command(&mut a, number, parameters);
        expect(&mut a, answer, TAKEN, read);
    }
    expect(&mut a, answer, SECTOR, read);
    a.sb(ZERO, REQUEST, S0); // drops what is left of the sector before
    a.li(T0, 0x80); // the sector goes to the data register
    a.sb(T0, REQUEST, S0);
    a.la(T1, colour);
    for byte in 0..4 {
        a.lbu(T0, DATA_BYTE, S0);
        a.sb(T0, byte, T1);
    }
    a.lw(A0, 0, T1);
    fill(&mut a, rectangle);

    let closed = a.here();
    lid(&mut a, answer);
    a.beq(V0, ZERO, closed);
    a.li(A0, game::bgr(OPEN));
    fill(&mut a, rectangle);
    let open = a.here();
    lid(&mut a, answer);
    a.bne(V0, ZERO, open);
    a.j(read);
    a.assemble()
}

/// A routine that waits for an answer of the drive: its kind in `S2`, and its first byte,
/// the status, in `V0`.
fn answer(a: &mut Assembler) -> Label {
    let entry = a.here();
    a.li(T0, 1);
    a.sb(T0, BANK, S0);
    a.lbu(S2, FLAGS, S0);
    a.andi(S2, S2, 7);
    a.beq(S2, ZERO, entry);
    a.lbu(V0, ANSWER, S0);
    a.li(T0, 7);
    a.sb(T0, FLAGS, S0);
    a.sb(ZERO, BANK, S0);
    a.ret();
    entry
}

/// Waits long enough for a command to be answered, about a hundredth of a second, and drops
/// the answer, if any: one left over would pass for that of the next command.
fn drop_answer(a: &mut Assembler) {
    a.li(T0, 0x10000);
    let wait = a.here();
    a.addiu(T0, T0, -1);
    a.bne(T0, ZERO, wait);
    a.li(T0, 1);
    a.sb(T0, BANK, S0);
    a.li(T0, 7);
    a.sb(T0, FLAGS, S0);
}

fn command(a: &mut Assembler, number: u32, parameters: &[u32]) {
    a.sb(ZERO, BANK, S0);
    for &parameter in parameters {
        a.li(T0, parameter);
        a.sb(T0, PARAMETER, S0);
    }
    a.li(T0, number);
    a.sb(T0, COMMAND, S0);
}

/// Goes to `otherwise` when the next answer is not of `kind`.
fn expect(a: &mut Assembler, answer: Label, kind: u32, otherwise: Label) {
    a.jal(answer);
    a.li(T0, kind);
    a.bne(S2, T0, otherwise);
}

/// Leaves in `V0` whether the lid is open.
fn lid(a: &mut Assembler, answer: Label) {
    command(a, GET_STATUS, &[]);
    a.jal(answer);
    a.andi(V0, V0, LID);
}

/// Fills the picture with `A0`.
fn fill(a: &mut Assembler, rectangle: Label) {
    a.li(A1, game::pair(0, 0));
    a.li(A2, game::pair(game::WIDTH, Television::Ntsc.lines()));
    a.jal(rectangle);
}

fn discs() -> anyhow::Result<[Disc; 2]> {
    Ok([
        disc("SLUS_000.00", COLOURS[0])?,
        disc("SLUS_000.01", COLOURS[1])?,
    ])
}

fn shows(console: &Console, colour: Rgb) -> anyhow::Result<()> {
    let shown = console.players.picture.pixel((4, 16));
    ensure!(close(shown, colour), "{shown:?} in place of {colour:?}");
    Ok(())
}

fn run(console: &mut Console, changer: &mut Changer, frames: usize) -> anyhow::Result<()> {
    for _ in 0..frames {
        changer.before_frame(&mut console.core, FRAME);
        console.run(1)?;
    }
    Ok(())
}

#[test]
fn a_game_reads_the_disc_the_player_changes_to() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut console = Console::load_set(&discs()?, 1)?;
    let mut changer = Changer::new(Set::default(), discs::status(&mut console.core));
    let status = |disc, error| DiscStatus {
        discs: 2,
        disc,
        error,
    };
    assert_eq!(changer.status(), status(1, false));
    run(&mut console, &mut changer, READ_FRAMES)?;
    shows(&console, COLOURS[0])?;
    let card = console
        .core
        .memory_mut(Memory::SaveRam)
        .context("no memory card")?;
    for (byte, value) in card.iter_mut().zip((0..=u8::MAX).cycle()) {
        *byte = value;
    }
    let card = card.to_vec();

    changer.choose(2);
    run(&mut console, &mut changer, LID_FRAMES - 10)?;
    shows(&console, OPEN)?;
    run(&mut console, &mut changer, READ_FRAMES)?;
    shows(&console, COLOURS[1])?;
    assert_eq!(changer.status(), status(2, false));
    assert_eq!(console.core.memory(Memory::SaveRam), Some(card.as_slice()));
    Ok(())
}

#[test]
fn a_disc_that_is_gone_gives_way_to_the_one_before() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut console = Console::load_set(&discs()?, 1)?;
    let mut changer = Changer::new(Set::default(), discs::status(&mut console.core));
    run(&mut console, &mut changer, READ_FRAMES)?;
    console.remove_disc(2)?;
    changer.choose(2);
    run(&mut console, &mut changer, LID_FRAMES + READ_FRAMES)?;
    shows(&console, COLOURS[0])?;
    let status = changer.status();
    assert_eq!((status.disc, status.error), (1, true));
    Ok(())
}

#[test]
fn a_game_starts_with_another_disc_than_the_first() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut console = Console::load_set_from(&discs()?, 2, 1)?;
    let mut changer = Changer::new(Set::default(), discs::status(&mut console.core));
    assert_eq!(changer.status().disc, 2);
    run(&mut console, &mut changer, READ_FRAMES)?;
    shows(&console, COLOURS[1])
}

#[test]
fn a_game_whose_last_disc_is_gone_starts_with_the_first() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut console = Console::load_set_without(&discs()?, 2, 1)?;
    let mut changer = Changer::new(Set::default(), discs::status(&mut console.core));
    assert_eq!(changer.status().disc, 1);
    run(&mut console, &mut changer, READ_FRAMES)?;
    shows(&console, COLOURS[0])
}
