//! The PlayStation test game, from the console's machine code.
//!
//! At boot it looks for its file on the memory card, through the BIOS as
//! games do: when the file holds the signature the background takes colour
//! B, otherwise the game creates the file, writes the signature and the
//! background takes colour A. It then draws a pattern, plays a tone and
//! shows forever the buttons it reads.

use crate::disc::{Disc, LOAD_ADDRESS};
use crate::mips::{A0, A1, A2, A3, Assembler, Label, S0, S1, S2, S3, S4, T0, T1, T2, V0, ZERO};

/// The bytes the game keeps in its file on the memory card.
pub const SIGNATURE: &[u8; 4] = b"HRTH";

/// A colour as the picture shows it.
pub type Rgb = [u8; 3];
pub const BLACK: Rgb = [0x00; 3];
pub const WHITE: Rgb = [0xFF; 3];

/// The background of a first run, and of a run that finds its file.
pub const FIRST: Rgb = [0xFF, 0x00, 0x00];
pub const AGAIN: Rgb = [0x00, 0xFF, 0x00];

/// The colour of the lines a television hides, which no player may see.
pub const OVERSCAN: Rgb = [0xFF, 0x00, 0xFF];

/// The colour bars, from left to right, each [`BAR_WIDTH`] pixels wide.
pub const BARS: [Rgb; 4] = [
    [0xFF, 0xFF, 0xFF],
    [0xFF, 0xFF, 0x00],
    [0x00, 0xFF, 0xFF],
    [0x00, 0x00, 0xFF],
];
pub const BAR_WIDTH: u32 = 32;
/// The first bar, in the coordinates of the frame buffer.
pub const BARS_AT: (u32, u32) = (32, 48);
pub const BARS_HEIGHT: u32 = 64;

/// The squares that show the 16 buttons, in the order the controller sends
/// them: select, L3, R3, start, up, right, down, left, L2, R2, L1, R1,
/// triangle, circle, cross, square.
pub const BUTTONS_AT: (u32, u32) = (32, 160);
pub const BUTTON_PITCH: u32 = 16;
pub const BUTTON_SIZE: u32 = 12;
pub const RELEASED: Rgb = BLACK;
pub const PRESSED: Rgb = WHITE;

/// The width of the game's picture in pixels.
pub const WIDTH: u32 = 320;

/// Lines at the top and at the bottom of an NTSC picture that a television
/// hides.
pub const NTSC_OVERSCAN: u32 = 8;

/// The signal of the television the disc is made for.
#[derive(Clone, Copy)]
pub enum Television {
    Ntsc,
    Pal,
}

impl Television {
    /// Lines of the game's picture.
    pub fn lines(self) -> u32 {
        match self {
            Television::Ntsc => 240,
            Television::Pal => 256,
        }
    }

    /// First line of the signal that carries the picture.
    fn first_line(self) -> u32 {
        match self {
            Television::Ntsc => 16,
            Television::Pal => 36,
        }
    }

    /// The name of the executable, whose first letters are those of a
    /// European or of an American game.
    pub fn executable(self) -> &'static str {
        match self {
            Television::Ntsc => "SLUS_000.00",
            Television::Pal => "SLES_000.00",
        }
    }
}

/// The disc of the game.
pub fn disc(television: Television) -> anyhow::Result<Disc> {
    let program = program(television)?;
    Ok(Disc::new(television.executable(), &program))
}

/// Whether the memory card holds the signature: in the first sector of the
/// game's file, which is the first file of the card and so its first block.
pub fn is_saved(card: &[u8]) -> bool {
    card.get(0x2000..0x2000 + SIGNATURE.len()) == Some(SIGNATURE)
}

/// Registers, as offsets from the start of the hardware registers' page.
pub const IO: u32 = 0x1F80_1000;
const GP0: i16 = 0x810;
const GP1: i16 = 0x814;
/// The command of `GP1` that shows the picture.
pub const GPU_DISPLAY_ON: u32 = 0x0300_0000;
const SPU_VOICE_0: i16 = 0xC00;
const SPU_MAIN_VOLUME: i16 = 0xD80;
const SPU_KEY_ON: i16 = 0xD88;
const SPU_TRANSFER_ADDRESS: i16 = 0xDA6;
const SPU_TRANSFER_DATA: i16 = 0xDA8;
const SPU_CONTROL: i16 = 0xDAA;
const SPU_STATUS: i16 = 0xDAE;

/// Functions of the BIOS, by table and number.
const INIT_PAD: (u32, u32) = (0xB0, 0x12);
const START_PAD: (u32, u32) = (0xB0, 0x13);
const OPEN: (u32, u32) = (0xB0, 0x32);
const READ: (u32, u32) = (0xB0, 0x34);
const WRITE: (u32, u32) = (0xB0, 0x35);
const CLOSE: (u32, u32) = (0xB0, 0x36);
const INIT_CARD: (u32, u32) = (0xB0, 0x4A);
const START_CARD: (u32, u32) = (0xB0, 0x4B);
const BU_INIT: (u32, u32) = (0xA0, 0x70);

/// Modes of `OPEN`: a file of one block is created, then opened again.
const FOR_READING: u32 = 0x0001;
const FOR_WRITING: u32 = 0x0002;
const CREATED: u32 = 0x0001_0200;

/// Files of a memory card are read and written in sectors.
const CARD_SECTOR: u32 = 128;

/// The pitch of the tone in hertz: a block of 28 samples that the voice
/// plays at a quarter of its rate, 44,100 Hz.
pub const TONE_FREQUENCY: u32 = 44_100 / 4 / 28;

/// The tone: 14 samples high and 14 low, in one block that loops on itself.
const TONE: [u8; 16] = [
    0x00, 0x07, 0x77, 0x77, 0x77, 0x77, 0x77, 0x77, 0x77, 0x99, 0x99, 0x99, 0x99, 0x99, 0x99, 0x99,
];
/// Where the tone goes in the sound memory, after its capture buffers.
const TONE_AT: u32 = 0x1000;

/// A colour as GPU commands take it.
pub fn bgr([red, green, blue]: Rgb) -> u32 {
    u32::from_le_bytes([red, green, blue, 0])
}

/// Two 16-bit numbers in one word: coordinates or a size.
pub fn pair(x: u32, y: u32) -> u32 {
    y << 16 | x
}

/// The program; the registers `S0` to `S4` keep their value across calls
/// to the BIOS and to `rectangle`.
fn program(television: Television) -> anyhow::Result<Vec<u8>> {
    let mut a = Assembler::new(LOAD_ADDRESS);
    let main = a.label();
    a.j(main);

    let file_name = a.data(b"bu00:HEARTH\0");
    let tone = a.data(&TONE);
    let signature = a.data(SIGNATURE);
    a.data(&[0; CARD_SECTOR as usize - SIGNATURE.len()]);
    let sector = a.data(&[0; CARD_SECTOR as usize]);
    // What the BIOS reads from each controller: a status, a type, then the
    // buttons as two bytes in which 0 means pressed.
    let pads = a.data(&[0xFF; 2 * PAD_BUFFER as usize]);
    let rectangle = rectangle(&mut a);

    a.bind(main);
    a.li(S0, IO);
    set_up_picture(&mut a, television);
    set_up_controllers(&mut a, pads);
    choose_background(&mut a, file_name, signature, sector);
    draw_pattern(&mut a, television, rectangle);
    gpu_control(&mut a, GPU_DISPLAY_ON);
    play_tone(&mut a, tone);
    show_buttons(&mut a, pads, rectangle);
    a.assemble()
}

/// Bytes of the BIOS's buffer for one controller.
const PAD_BUFFER: u32 = 0x22;

/// A routine that fills the rectangle at `A1`, of size `A2`, with `A0`.
pub fn rectangle(a: &mut Assembler) -> Label {
    let entry = a.here();
    a.lw(T0, GP1, S0);
    a.li(T1, 1 << 26); // ready for a command
    a.and(T0, T0, T1);
    a.beq(T0, ZERO, entry);
    a.li(T0, 0x6000_0000); // opaque rectangle of any size
    a.addu(T0, T0, A0);
    a.sw(T0, GP0, S0);
    a.sw(A1, GP0, S0);
    a.sw(A2, GP0, S0);
    a.ret();
    entry
}

pub fn gpu_control(a: &mut Assembler, command: u32) {
    a.li(T0, command);
    a.sw(T0, GP1, S0);
}

pub fn set_up_picture(a: &mut Assembler, television: Television) {
    let first = television.first_line();
    let last = first + television.lines();
    let mode = match television {
        Television::Ntsc => 0x01, // 320 pixels, 15 bits
        Television::Pal => 0x09,
    };
    gpu_control(a, 0); // reset, display off
    gpu_control(a, 0x0800_0000 | mode);
    gpu_control(a, 0x0600_0000 | (0x260 + WIDTH * 8) << 12 | 0x260);
    gpu_control(a, 0x0700_0000 | last << 10 | first);
    for command in [
        0xE100_0400, // drawing to the displayed area allowed, no dithering
        0xE300_0000, // drawing area, from (0, 0)
        0xE400_0000 | (television.lines() - 1) << 10 | (WIDTH - 1),
        0xE500_0000, // no drawing offset
    ] {
        a.li(T0, command);
        a.sw(T0, GP0, S0);
    }
}

fn call(a: &mut Assembler, (table, function): (u32, u32)) {
    a.bios(table, function);
}

/// Starts the BIOS's controller and memory card drivers.
fn set_up_controllers(a: &mut Assembler, pads: Label) {
    a.li(A0, 1); // the controllers are read too
    call(a, INIT_CARD);
    a.la(A0, pads);
    a.li(A1, PAD_BUFFER);
    a.addiu(A2, A0, PAD_BUFFER as i16);
    a.li(A3, PAD_BUFFER);
    call(a, INIT_PAD);
    call(a, START_PAD);
    call(a, START_CARD);
    call(a, BU_INIT);
}

/// Leaves the background in `S1`: colour B when the file holds the
/// signature, else colour A once the file is written.
fn choose_background(a: &mut Assembler, file_name: Label, signature: Label, sector: Label) {
    let open = |a: &mut Assembler, mode: u32, missing: Label| {
        a.la(A0, file_name);
        a.li(A1, mode);
        call(a, OPEN);
        a.move_(S2, V0);
        a.bltz(S2, missing);
    };
    let transfer = |a: &mut Assembler, function: (u32, u32), buffer: Label| {
        a.move_(A0, S2);
        a.la(A1, buffer);
        a.li(A2, CARD_SECTOR);
        call(a, function);
    };
    let close = |a: &mut Assembler| {
        a.move_(A0, S2);
        call(a, CLOSE);
    };
    let (fresh, done) = (a.label(), a.label());

    open(a, FOR_READING, fresh);
    transfer(a, READ, sector);
    close(a);
    a.la(T0, sector);
    a.lw(T0, 0, T0);
    a.la(T1, signature);
    a.lw(T1, 0, T1);
    a.li(S1, bgr(AGAIN));
    a.beq(T0, T1, done);

    a.bind(fresh);
    a.li(S1, bgr([0; 3])); // black when the card cannot be written
    open(a, CREATED, done);
    close(a);
    open(a, FOR_WRITING, done);
    transfer(a, WRITE, signature);
    close(a);
    a.li(S1, bgr(FIRST));
    a.bind(done);
}

fn draw_pattern(a: &mut Assembler, television: Television, rectangle: Label) {
    let mut fill = |colour: Option<Rgb>, (x, y): (u32, u32), (width, height): (u32, u32)| {
        match colour {
            Some(colour) => a.li(A0, bgr(colour)),
            None => a.move_(A0, S1),
        }
        a.li(A1, pair(x, y));
        a.li(A2, pair(width, height));
        a.jal(rectangle);
    };
    let lines = television.lines();
    fill(None, (0, 0), (WIDTH, lines));
    if let Television::Ntsc = television {
        for y in [0, lines - NTSC_OVERSCAN] {
            fill(Some(OVERSCAN), (0, y), (WIDTH, NTSC_OVERSCAN));
        }
    }
    let (x, y) = BARS_AT;
    for (bar, colour) in (0..).zip(BARS) {
        fill(
            Some(colour),
            (x + bar * BAR_WIDTH, y),
            (BAR_WIDTH, BARS_HEIGHT),
        );
    }
}

fn play_tone(a: &mut Assembler, tone: Label) {
    let write = |a: &mut Assembler, register: i16, value: u32| {
        a.li(T0, value);
        a.sh(T0, register, S0);
    };
    // Waits until the sound unit has taken the last transfer in, or has
    // changed to the transfer mode `mode`.
    let wait = |a: &mut Assembler, mask: u16, value: u32| {
        let again = a.here();
        a.lhu(T0, SPU_STATUS, S0);
        a.andi(T0, T0, mask);
        a.li(T1, value);
        a.bne(T0, T1, again);
    };
    write(a, SPU_CONTROL, 0xC000); // on, not muted, transfers stopped
    wait(a, 0x30, 0);
    write(a, SPU_TRANSFER_ADDRESS, TONE_AT / 8);
    a.la(T2, tone);
    for offset in (0..TONE.len() as i16).step_by(2) {
        a.lhu(T0, offset, T2);
        a.sh(T0, SPU_TRANSFER_DATA, S0);
    }
    write(a, SPU_CONTROL, 0xC010); // the queue goes to the sound memory
    wait(a, 0x430, 0x10);
    for channel in [0, 2] {
        write(a, SPU_MAIN_VOLUME + channel, 0x3FFF);
        write(a, SPU_VOICE_0 + channel, 0x1FFF);
    }
    write(a, SPU_VOICE_0 + 4, 0x0400); // a quarter of 44,100 Hz
    write(a, SPU_VOICE_0 + 6, TONE_AT / 8);
    write(a, SPU_VOICE_0 + 8, 0x000F); // attack at once, full sustain level
    write(a, SPU_VOICE_0 + 10, 0x0000); // sustain until the key is released
    write(a, SPU_KEY_ON, 1);
}

/// Draws forever one square per button of the first controller.
fn show_buttons(a: &mut Assembler, pads: Label, rectangle: Label) {
    let (x, y) = BUTTONS_AT;
    let every_time = a.here();
    a.la(S2, pads);
    a.lhu(S2, 2, S2);
    a.li(S3, pair(x, y));
    a.li(S4, 16);

    let next = a.here();
    let released = a.label();
    a.li(A0, bgr(RELEASED));
    a.andi(T0, S2, 1);
    a.bne(T0, ZERO, released);
    a.li(A0, bgr(PRESSED));
    a.bind(released);
    a.move_(A1, S3);
    a.li(A2, pair(BUTTON_SIZE, BUTTON_SIZE));
    a.jal(rectangle);
    a.srl(S2, S2, 1);
    a.addiu(S3, S3, BUTTON_PITCH as i16);
    a.addiu(S4, S4, -1);
    a.bne(S4, ZERO, next);

    // About a thousandth of a second.
    a.li(T0, 0x2000);
    let pause = a.here();
    a.addiu(T0, T0, -1);
    a.bne(T0, ZERO, pause);
    a.j(every_time);
}
