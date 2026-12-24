//! The PSP test game, written here from MIPS machine code, and its tests: an
//! unencrypted program on a disc, which draws in the console's frame buffer,
//! plays a tone and keeps a file in its memory stick's save data. No third-party
//! game is stored or downloaded, and the tests control every byte the core sees.

mod disc;

use std::os::unix::process::ExitStatusExt as _;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context as _, bail, ensure};
use hearth_games::GameButton;
use rustix::process::Signal;

use crate::controls::{self, Control};
use crate::games::{BLACK, Rgb, SIGNATURE};
use crate::machine::Machine;
use crate::support::harness::{self, Frame, Game, Launch, Session, wait_until};
use crate::video::layout;
use crate::{SERIAL, core_library, game_loaded_field, manifest_arguments};

pub const CORE: &str = "ppsspp";
const FILE_NAME: &str = "game.cso";

/// Width and height of the console's screen in pixels, which are square.
const SCREEN: (u32, u32) = (480, 272);

/// The power of a GPU, as the shell gives it to the game host, that draws three
/// times the console's screen, which covers the output's.
const GPU_POWER: &str = "1638";

/// The save file in the save directory the host gives the core. It holds the
/// signature alone.
const SAVE_FILE: &str = "PSP/SAVEDATA/HRTH00001/DATA.BIN";

/// The upper half of the screen in a first run, and in one that finds the save.
const FIRST: Rgb = [0xFF, 0, 0];
const AGAIN: Rgb = [0, 0, 0xFF];

/// Where the program is in memory: the start of the memory of games.
const BASE: u32 = 0x0880_4000;

/// Where its parts are from there, after the code. A stub is two instructions
/// for a function of the system, which the core fills in.
const PATH: u32 = 0x200;
const DIRECTORY: u32 = 0x230;
const SIGNATURE_AT: u32 = 0x258;
const MODULE: u32 = 0x280;
const LIBRARIES: u32 = 0x2C0;
const FUNCTIONS: u32 = 0x350;
const NAMES: u32 = 0x3A0;
const TONE: u32 = 0x400;
const STUBS: u32 = 0x1000;
const DRAWING: u32 = 0x10A0;
const QUESTION: u32 = 0x1100;
const SAVE: u32 = 0x1400;
const SIZE: u32 = 0x1A00;

/// The system's functions the program calls, by library, in the order of their
/// stubs. A function is known by the start of the SHA-1 of its name.
const IMPORTS: [(&[u8], &[u32]); 7] = [
    (
        b"IoFileMgrForUser\0",
        &[
            0x109F_50BC, // sceIoOpen
            0x6A63_8D83, // sceIoRead
            0x42EC_03AC, // sceIoWrite
            0x810C_4BC3, // sceIoClose
            0x06A7_0004, // sceIoMkdir
        ],
    ),
    (
        b"sceDisplay\0",
        &[
            0x0E20_F177, // sceDisplaySetMode
            0x289D_82FE, // sceDisplaySetFrameBuf
            0x984C_27E7, // sceDisplayWaitVblankStart
        ],
    ),
    (
        b"sceCtrl\0",
        &[
            0x1F40_11E6, // sceCtrlSetSamplingMode
            0x3A62_2550, // sceCtrlPeekBufferPositive
        ],
    ),
    (
        b"sceAudio\0",
        &[
            0x5EC8_1C55, // sceAudioChReserve
            0x8C10_09B2, // sceAudioOutput
        ],
    ),
    (
        b"LoadExecForUser\0",
        &[
            0x0557_2A5F, // sceKernelExitGame
        ],
    ),
    (
        b"sceUtility\0",
        &[
            0x2AD8_E239, // sceUtilityMsgDialogInitStart
            0x95FC_253B, // sceUtilityMsgDialogUpdate
            0x50C4_CD57, // sceUtilitySavedataInitStart
            0xD4B9_5FFB, // sceUtilitySavedataUpdate
        ],
    ),
    (
        b"sceGe_user\0",
        &[
            0xAB49_E76A, // sceGeListEnQueue
        ],
    ),
];

/// The program looks for its save, writes it if there is none, then paints the
/// screen for ever: the upper half tells whether it found the save, and the
/// lower half is the state of the controller as two colours, one above the
/// other. The first has the low byte of the buttons in red, the high one in green
/// and the stick, left to right, in blue; the second has the stick, top to
/// bottom, in red.
/// The tone goes on all along.
/// `jal` jumps to a stub, and the instruction after a jump runs before it.
#[rustfmt::skip]
const PROGRAM: [u32; 102] = [
    0x27BD_FFE0, // 000 start: addiu sp, sp, -32
    0x3C04_0880, // 004 lui a0, %hi(path)
    0x3484_4200, // 008 ori a0, a0, %lo(path)
    0x2405_0001, // 00c li a1, 1
    0x0000_3025, // 010 move a2, zero
    0x0E20_1400, // 014 jal open                              ; sceIoOpen(path, read)
    0x3C11_00FF, // 018 lui s1, 0xff                          ; saved: blue
    0x0440_0011, // 01c bltz v0, fresh
    0x0040_8025, // 020 move s0, v0
    0x0200_2025, // 024 move a0, s0
    0x3C05_0880, // 028 lui a1, %hi(buffer)
    0x34A5_4260, // 02c ori a1, a1, %lo(buffer)
    0x2406_0004, // 030 li a2, 4
    0x0E20_1402, // 034 jal read
    0x0000_0000, // 038 nop
    0x0E20_1406, // 03c jal close
    0x0200_2025, // 040 move a0, s0
    0x3C08_0880, // 044 lui t0, %hi(buffer)
    0x3508_4260, // 048 ori t0, t0, %lo(buffer)
    0x8D08_0000, // 04c lw t0, 0(t0)
    0x3C09_0880, // 050 lui t1, %hi(signature)
    0x3529_4258, // 054 ori t1, t1, %lo(signature)
    0x8D29_0000, // 058 lw t1, 0(t1)
    0x1109_0015, // 05c beq t0, t1, display
    0x0000_0000, // 060 nop
    0x3C04_0880, // 064 fresh: lui a0, %hi(directory)
    0x3484_4230, // 068 ori a0, a0, %lo(directory)
    0x2405_01FF, // 06c li a1, 0777
    0x0E20_1408, // 070 jal mkdir
    0x2411_00FF, // 074 li s1, 255                            ; first run: red
    0x3C04_0880, // 078 lui a0, %hi(path)
    0x3484_4200, // 07c ori a0, a0, %lo(path)
    0x2405_0602, // 080 li a1, 0x602
    0x2406_01FF, // 084 li a2, 0777
    0x0E20_1400, // 088 jal open                              ; sceIoOpen(path, write | create | truncate)
    0x0000_0000, // 08c nop
    0x0040_8025, // 090 move s0, v0
    0x0200_2025, // 094 move a0, s0
    0x3C05_0880, // 098 lui a1, %hi(signature)
    0x34A5_4258, // 09c ori a1, a1, %lo(signature)
    0x2406_0004, // 0a0 li a2, 4
    0x0E20_1404, // 0a4 jal write
    0x0000_0000, // 0a8 nop
    0x0E20_1406, // 0ac jal close
    0x0200_2025, // 0b0 move a0, s0
    0x0000_2025, // 0b4 display: move a0, zero
    0x2405_01E0, // 0b8 li a1, 480
    0x2406_0110, // 0bc li a2, 272
    0x0E20_140A, // 0c0 jal set_mode
    0x0000_0000, // 0c4 nop
    0x3C04_0400, // 0c8 lui a0, 0x400                         ; video memory
    0x2405_0200, // 0cc li a1, 512
    0x2406_0003, // 0d0 li a2, 3
    0x2407_0001, // 0d4 li a3, 1
    0x0E20_140C, // 0d8 jal set_frame                         ; 512 pixels a row, 32 bits, at the next vertical blank
    0x0000_0000, // 0dc nop
    0x0E20_1410, // 0e0 jal sampling
    0x2404_0001, // 0e4 li a0, 1                              ; the stick is read too
    0x2404_FFFF, // 0e8 li a0, -1
    0x2405_0300, // 0ec li a1, 768
    0x0E20_1414, // 0f0 jal reserve                           ; sceAudioChReserve(any, 768, stereo)
    0x0000_3025, // 0f4 move a2, zero
    0x0040_9825, // 0f8 move s3, v0
    0x3C04_0880, // 0fc frame: lui a0, %hi(buffer)
    0x3484_4260, // 100 ori a0, a0, %lo(buffer)
    0x0E20_1412, // 104 jal pad
    0x2405_0001, // 108 li a1, 1
    0x0260_2025, // 10c move a0, s3
    0x3405_8000, // 110 li a1, 0x8000
    0x3C06_0880, // 114 lui a2, %hi(tone)
    0x0E20_1416, // 118 jal output                            ; refused while the last one plays
    0x34C6_4400, // 11c ori a2, a2, %lo(tone)
    0x3C08_0880, // 120 lui t0, %hi(buffer)
    0x3508_4260, // 124 ori t0, t0, %lo(buffer)
    0x9509_0004, // 128 lhu t1, 4(t0)                         ; the buttons
    0x910A_0008, // 12c lbu t2, 8(t0)                         ; the stick, left to right
    0x9114_0009, // 130 lbu s4, 9(t0)                         ; the stick, top to bottom
    0x000A_5400, // 134 sll t2, t2, 16
    0x012A_9025, // 138 or s2, t1, t2
    0x3C08_4400, // 13c lui t0, 0x4400                        ; video memory, not cached
    0x3C09_4404, // 140 lui t1, 0x4404                        ; its row 136
    0x3529_4000, // 144 ori t1, t1, 0x4000
    0x3C0A_4406, // 148 lui t2, 0x4406                        ; its row 204
    0x354A_6000, // 14c ori t2, t2, 0x6000
    0x3C0B_4408, // 150 lui t3, 0x4408                        ; its row 272
    0x356B_8000, // 154 ori t3, t3, 0x8000
    0xAD11_0000, // 158 upper: sw s1, 0(t0)
    0x2508_0004, // 15c addiu t0, t0, 4
    0x1509_FFFD, // 160 bne t0, t1, upper
    0x0000_0000, // 164 nop
    0xAD12_0000, // 168 middle: sw s2, 0(t0)
    0x2508_0004, // 16c addiu t0, t0, 4
    0x150A_FFFD, // 170 bne t0, t2, middle
    0x0000_0000, // 174 nop
    0xAD14_0000, // 178 lower: sw s4, 0(t0)
    0x2508_0004, // 17c addiu t0, t0, 4
    0x150B_FFFD, // 180 bne t0, t3, lower
    0x0000_0000, // 184 nop
    0x0E20_140E, // 188 jal vblank
    0x0000_0000, // 18c nop
    0x1000_FFDA, // 190 b frame
    0x0000_0000, // 194 nop
];

/// Instructions that take the place of the program's own from an address on.
struct Change {
    at: u32,
    code: &'static [u32],
}

/// Where the program has opened its new save, where it begins to draw, and where
/// it begins and ends a frame.
const WRITING: u32 = 0x94;
const DISPLAY: u32 = 0xB4;
const FRAME: u32 = 0xFC;
const FRAME_END: u32 = 0x194;

#[rustfmt::skip]
const QUIT: Change = Change { at: DISPLAY, code: &[
    0x0E20_1418, // jal exit
    0x0000_0000, // nop
] };
#[rustfmt::skip]
const CRASH: Change = Change { at: DISPLAY, code: &[
    0x0000_0008, // jr zero                                   ; no memory there
    0x0000_0000, // nop
] };

/// The colour of the upper half goes up by one at each frame.
#[rustfmt::skip]
const COUNT: Change = Change { at: FRAME_END, code: &[
    0x2631_0001, // addiu s1, s1, 1                           ; runs before the jump to the next frame
] };

/// The program asks a question in a dialog of the console, which draws where the
/// graphics processor was last told to.
#[rustfmt::skip]
const ASK: Change = Change { at: FRAME, code: &[
    0x3C04_0880, // lui a0, %hi(drawing)
    0x3484_50A0, // ori a0, a0, %lo(drawing)
    0x0000_2825, // move a1, zero
    0x2406_FFFF, // li a2, -1
    0x0E20_1422, // jal draw
    0x0000_3825, // move a3, zero
    0x3C04_0880, // lui a0, %hi(question)
    0x0E20_141A, // jal ask
    0x3484_5100, // ori a0, a0, %lo(question)
    0x0E20_141C, // update: jal update_dialog
    0x2404_0001, // li a0, 1
    0x0E20_140E, // jal vblank
    0x0000_0000, // nop
    0x1000_FFFB, // b update
    0x0000_0000, // nop
] };

/// The program writes 4 MB to its file, for ever: time enough to see half a write.
const WRITTEN: u64 = 0x40_0000;
#[rustfmt::skip]
const WRITE: Change = Change { at: WRITING, code: &[
    0x0200_2025, // again: move a0, s0
    0x3C05_0880, // lui a1, %hi(start)
    0x34A5_4000, // ori a1, a1, %lo(start)
    0x0E20_1404, // jal write
    0x3C06_0040, // lui a2, 0x40
    0x0E20_140E, // jal vblank
    0x0000_0000, // nop
    0x1000_FFF8, // b again
    0x0000_0000, // nop
] };

/// The program saves with the console's own function, which shows nothing.
const SAVED: &str = "PSP/SAVEDATA/HRTH00001AUTO";
#[rustfmt::skip]
const AUTOSAVE: Change = Change { at: FRAME, code: &[
    0x3C04_0880, // lui a0, %hi(save)
    0x0E20_141E, // jal save
    0x3484_5400, // ori a0, a0, %lo(save)
    0x0E20_1420, // update: jal update_save
    0x2404_0001, // li a0, 1
    0x0E20_140E, // jal vblank
    0x0000_0000, // nop
    0x1000_FFFB, // b update
    0x0000_0000, // nop
] };

fn write_words(target: &mut [u8], words: &[u32]) {
    for (word, bytes) in words.iter().zip(target.chunks_exact_mut(4)) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
}

/// The program as the console has it in memory.
fn image(change: Option<&Change>) -> Vec<u8> {
    let mut image = vec![0; SIZE as usize];
    let mut put = |at: u32, bytes: &[u8]| {
        image[at as usize..][..bytes.len()].copy_from_slice(bytes);
    };
    put(PATH, b"ms0:/PSP/SAVEDATA/HRTH00001/DATA.BIN\0");
    put(DIRECTORY, b"ms0:/PSP/SAVEDATA/HRTH00001\0");
    put(SIGNATURE_AT, SIGNATURE);
    put(MODULE + 4, b"hearth");
    // A square wave of 459 Hz, in 16-bit samples for two sides.
    for sample in 0..768 {
        let level: i16 = if sample / 48 % 2 == 0 { 8192 } else { -8192 };
        put(TONE + 4 * sample, &[level.to_le_bytes(); 2].concat());
    }

    const DRAWING_COMMANDS: [u32; 6] = [
        0x9C00_0000, // in video memory
        0x9D04_0200, // 512 pixels a row
        0xD200_0003, // 32 bits
        0x1604_3DDF, // up to (479, 271)
        0x0F00_0000, // finish
        0x0C00_0000, // end
    ];
    put(DRAWING, &DRAWING_COMMANDS.map(u32::to_le_bytes).concat());
    // What `sceUtilityMsgDialogInitStart` takes: its size, English, Cross to
    // accept, and the priorities of the threads of the dialog.
    let question = [580_u32, 1, 1, 0x11, 0x13, 0x12, 0x10];
    put(QUESTION, &question.map(u32::to_le_bytes).concat());
    put(QUESTION + 0x34, &1_u32.to_le_bytes()); // a text
    put(QUESTION + 0x3C, b"Save the game?");
    put(QUESTION + 0x23C, &0x10_u32.to_le_bytes()); // yes or no

    // What `sceUtilitySavedataInitStart` takes: as above, to save at once and
    // unasked, under a name of the game and one of the save.
    let save = [1480_u32, 1, 1, 0x11, 0x13, 0x12, 0x10];
    put(SAVE, &save.map(u32::to_le_bytes).concat());
    put(SAVE + 0x30, &1_u32.to_le_bytes());
    put(SAVE + 0x3C, b"HRTH00001");
    put(SAVE + 0x4C, b"AUTO");
    put(SAVE + 0x64, b"DATA.BIN");
    let data = [BASE + SIGNATURE_AT, 4, 4]; // where it is, its room and its size
    put(SAVE + 0x74, &data.map(u32::to_le_bytes).concat());

    let (mut name_at, mut function, mut entries) = (NAMES, 0, Vec::new());
    for (name, functions) in IMPORTS {
        put(name_at, name);
        for (index, id) in (function..).zip(functions) {
            put(FUNCTIONS + 4 * index, &id.to_le_bytes());
        }
        entries.extend([
            BASE + name_at,
            0x4001_0000,                        // linked when the program loads
            (functions.len() as u32) << 16 | 5, // functions, and words in this entry
            BASE + FUNCTIONS + 4 * function,
            BASE + STUBS + 8 * function,
        ]);
        name_at += name.len() as u32;
        function += functions.len() as u32;
    }

    write_words(&mut image, &PROGRAM);
    if let Some(change) = change {
        write_words(&mut image[change.at as usize..], change.code);
    }
    write_words(&mut image[LIBRARIES as usize..], &entries);
    let libraries = [LIBRARIES, LIBRARIES + 4 * entries.len() as u32].map(|at| BASE + at);
    // The program exports nothing; its imports are in the last two words.
    write_words(
        &mut image[MODULE as usize + 0x20..],
        &[0, 0, 0, libraries[0], libraries[1]],
    );
    for stub in image[STUBS as usize..][..8 * function as usize].chunks_exact_mut(8) {
        write_words(stub, &[0x03E0_0008, 0]); // jr ra
    }
    image
}

/// The game file: the disc of the program.
fn game(change: Option<&Change>) -> Vec<u8> {
    disc::cso(&program(change))
}

/// The program as an ELF file with one segment.
fn program(change: Option<&Change>) -> Vec<u8> {
    const SEGMENT: u32 = 0x100;

    let mut elf = vec![0; SEGMENT as usize];
    elf[..7].copy_from_slice(b"\x7FELF\x01\x01\x01"); // 32 bits, little-endian
    write_words(
        &mut elf[0x10..],
        &[
            0x0008_0002, // MIPS, executable
            1,
            BASE,        // its first instruction
            0x34,        // the segment's header
            0,           // no section
            0x10A2_3001, // the console's processor
            0x0020_0034, // sizes of this header and of the segment's
            1,           // one segment
        ],
    );
    write_words(
        &mut elf[0x34..],
        &[
            1, // loaded
            SEGMENT,
            BASE,
            SEGMENT + MODULE, // the console reads here where the module's description is
            SIZE,
            SIZE,
            7, // readable, writable, executable
            0x10,
        ],
    );
    elf.extend(image(change));
    elf
}

/// The nub at rest.
const CENTRE: [u8; 2] = [0x80; 2];

/// Every control of the player's controller, the buttons of the console it
/// presses and where it puts the nub, from left to right and from top to bottom.
pub const CONTROLS: [(Control, u16, [u8; 2]); 24] = [
    (controls::SELECT, 0x0001, CENTRE),
    (controls::START, 0x0008, CENTRE),
    (controls::UP, 0x0010, CENTRE),
    (controls::RIGHT, 0x0020, CENTRE),
    (controls::DOWN, 0x0040, CENTRE),
    (controls::LEFT, 0x0080, CENTRE),
    (controls::L1, 0x0100, CENTRE),
    (controls::R1, 0x0200, CENTRE),
    (controls::NORTH, 0x1000, CENTRE),
    (controls::EAST, 0x2000, CENTRE),
    (controls::SOUTH, 0x4000, CENTRE),
    (controls::WEST, 0x8000, CENTRE),
    (controls::L2, 0, CENTRE),
    (controls::R2, 0, CENTRE),
    (controls::L3, 0, CENTRE),
    (controls::R3, 0, CENTRE),
    (controls::STICK_UP, 0, [0x80, 0]),
    (controls::STICK_DOWN, 0, [0x80, 0xFF]),
    (controls::STICK_LEFT, 0, [0, 0x80]),
    (controls::STICK_RIGHT, 0, [0xFF, 0x80]),
    (controls::RIGHT_STICK_UP, 0x0010, CENTRE),
    (controls::RIGHT_STICK_RIGHT, 0x0020, CENTRE),
    (controls::RIGHT_STICK_DOWN, 0x0040, CENTRE),
    (controls::RIGHT_STICK_LEFT, 0x0080, CENTRE),
];

/// The marks on the console, and the buttons they press.
pub const MARKS: [(GameButton, u32); 8] = [
    (GameButton::Select, 0x0001),
    (GameButton::Start, 0x0008),
    (GameButton::L, 0x0100),
    (GameButton::R, 0x0200),
    (GameButton::Triangle, 0x1000),
    (GameButton::Circle, 0x2000),
    (GameButton::Cross, 0x4000),
    (GameButton::Square, 0x8000),
];

/// The three colours of the screen, from the top.
fn screen(run: Rgb, buttons: u16, [x, y]: [u8; 2]) -> [Rgb; 3] {
    let [low, high] = buttons.to_le_bytes();
    [run, [low, high, x], [y, 0, 0]]
}

/// Runs frames until the game shows `expected` on its screen.
fn run_until(machine: &mut Machine, expected: [Rgb; 3]) -> anyhow::Result<()> {
    const LIMIT: usize = 600;
    let mut seen = None;
    for _ in 0..LIMIT {
        machine.run(1)?;
        // The picture is black while the core starts the game, on another thread.
        if let Some((width, pixels)) = machine.drawn()? {
            let (width, height) = (width as usize, pixels.len() / width as usize);
            let shown = [2, 5, 7].map(|eighth| pixels[(height * eighth / 8 * 2 + 1) * width / 2]);
            if shown == expected {
                return Ok(());
            }
            seen = Some(shown);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    bail!("expected {expected:02x?} within {LIMIT} frames, saw {seen:02x?}")
}

fn start() -> anyhow::Result<Machine> {
    let pads = vec![controls::controller(CORE)?];
    let mut machine = Machine::load(CORE, FILE_NAME, game(None), pads)?;
    run_until(&mut machine, screen(FIRST, 0, CENTRE))?;
    Ok(machine)
}

#[test]
fn psp_controls() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut machine = start()?;
    for (control, buttons, nub) in CONTROLS {
        machine.player.pads[0].apply(control.event(true));
        run_until(&mut machine, screen(FIRST, buttons, nub))
            .with_context(|| format!("{control:?}"))?;
        machine.player.pads[0].apply(control.event(false));
        run_until(&mut machine, screen(FIRST, 0, CENTRE))
            .with_context(|| format!("{control:?} let go"))?;
    }
    Ok(())
}

#[test]
fn psp_speed_and_sound() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    controls::check_machine_speed_and_sound(&mut start()?, 59.94)
}

/// Where an output shows the picture.
fn picture() -> layout::Rect {
    let (width, height) = harness::OUTPUT_SIZE;
    layout::fit(width, height, SCREEN.0 as f32 / SCREEN.1 as f32)
}

/// Whether an output shows the picture at `rect`, black around it, with
/// `colours` from its top.
fn shows(frame: &Frame, rect: layout::Rect, colours: [Rgb; 3]) -> bool {
    let (left, right) = (rect.x, rect.right() - 1);
    let row = |eighths: u32| rect.y + rect.height * eighths / 8;
    let bands = [(0, 4), (4, 6), (6, 8)].map(|(first, last)| (row(first), row(last) - 1));
    let filled = bands.iter().zip(colours).all(|(&(first, last), colour)| {
        // The edges between two colours are mixed.
        let first = if first == rect.y { first } else { first + 2 };
        let last = if last == rect.bottom() - 1 {
            last
        } else {
            last - 2
        };
        [left, right]
            .iter()
            .all(|&x| frame.pixel(x, first) == colour && frame.pixel(x, last) == colour)
    });
    let around = [rect.y - 1, rect.bottom()];
    filled && around.iter().all(|&y| frame.pixel(left, y) == BLACK)
}

/// Whether the save file is there and whole.
fn is_saved(session: &Session) -> bool {
    session.save_dir().is_ok_and(|directory| {
        std::fs::read(directory.join("core").join(SAVE_FILE)).is_ok_and(|bytes| bytes == SIGNATURE)
    })
}

/// Starts the game host on the file as the shell does.
fn start_game(session: &Session, content: &[u8]) -> anyhow::Result<Game> {
    start_game_with(session, content, GPU_POWER, None)
}

fn start_game_with(
    session: &Session,
    content: &[u8],
    gpu_power: &str,
    cache: Option<&Path>,
) -> anyhow::Result<Game> {
    let mut arguments = manifest_arguments(CORE)?;
    arguments.extend(["--gpu-power", gpu_power].map(str::to_owned));
    session.start_game(&Launch {
        core: &core_library(CORE)?,
        system: "psp",
        file_name: FILE_NAME,
        content,
        options: &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        cache,
    })
}

#[test]
fn ppsspp_runs_a_psp_game_and_finds_its_save_again() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let content = game(None);
    // Without the power of the GPU, the game is drawn at its console's own size.
    for (run, gpu_power, scale) in [(FIRST, "unknown", 1), (AGAIN, GPU_POWER, 3)] {
        let mut game = start_game_with(&session, &content, gpu_power, None)?;
        game.connect()?;
        let size = ["width", "height"].map(|name| game_loaded_field(&game, name));
        let [Ok(width), Ok(height)] = size else {
            bail!("no size of the picture:\n{}", game.log());
        };
        ensure!(
            (width as u32, height as u32) == (SCREEN.0 * scale, SCREEN.1 * scale),
            "{width}x{height}"
        );
        let expected = |frame: &Frame| shows(frame, picture(), screen(run, 0, CENTRE));
        session
            .capture_until(expected)
            .with_context(|| format!("log:\n{}", game.log()))?;
        wait_until(|| is_saved(&session), "the save file")?;
        game.signal(Signal::TERM)?;
        ensure!(game.exit_code()? == 0, "log:\n{}", game.log());
        ensure!(is_saved(&session), "the save is gone after the game");
        ensure!(
            !game.log().contains("core message"),
            "the core has something to say:\n{}",
            game.log()
        );
        let warnings = crate::environment_warnings(&game);
        ensure!(warnings.is_empty(), "{}", warnings.join("\n"));
    }
    Ok(())
}

#[test]
fn ppsspp_draws_at_the_scale_of_each_level() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    Machine::check_levels(CORE, FILE_NAME, &game(None), SCREEN)
}

#[test]
fn ppsspp_goes_down_a_level_in_play() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    Machine::check_levels_go_down(CORE, FILE_NAME, &game(None), SCREEN)
}

/// A game that quits ends the game host as the player would.
#[test]
fn a_game_that_quits_ends() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = start_game(&session, &game(Some(&QUIT)))?;
    let status = game.wait_own_exit()?;
    ensure!(status.success(), "{status}; log:\n{}", game.log());
    ensure!(is_saved(&session), "the save is gone");
    Ok(())
}

/// A crash, which the shell tells the player, is not the end of the game.
#[test]
fn a_game_that_crashes_is_a_crash() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = start_game(&session, &game(Some(&CRASH)))?;
    let status = game.wait_own_exit()?;
    ensure!(
        status.signal() == Some(libc::SIGABRT) && game.log().contains("The game crashed"),
        "{status}; log:\n{}",
        game.log()
    );
    ensure!(is_saved(&session), "the save is gone");
    Ok(())
}

/// A disc whose program is not one is refused, as any file the core cannot play.
#[test]
fn a_disc_without_a_program_is_refused() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = start_game(&session, &disc::cso(&[0xA5; 0x1000]))?;
    ensure!(game.exit_code()? == 2, "log:\n{}", game.log());
    Ok(())
}

/// A host that cannot open its window unloads the game before a first frame.
#[test]
fn a_psp_game_closes_before_its_first_frame() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    drop(Machine::load(CORE, FILE_NAME, game(None), Vec::new())?);
    Ok(())
}

/// The disc plays in every kind of file that the library imports.
#[test]
fn a_psp_game_runs_from_an_image_and_a_chd_file() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let image = disc::iso(&program(None));
    let chd = disc::chd(&image);
    for (name, content) in [("game.iso", image), ("game.chd", chd)] {
        let pads = vec![controls::controller(CORE)?];
        let mut machine = Machine::load(CORE, name, content, pads)?;
        run_until(&mut machine, screen(FIRST, 0, CENTRE)).context(name)?;
    }
    Ok(())
}

#[test]
fn a_psp_game_pauses_and_resumes() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let game = start_game(&session, &game(Some(&COUNT)))?;
    let client = game.connect()?;
    let picture = picture();
    let count = |frame: &Frame| frame.pixel(picture.x, picture.y);
    let runs = || -> anyhow::Result<Rgb> {
        let before = count(&session.capture()?);
        session
            .capture_until(|frame| ![BLACK, before].contains(&count(frame)))
            .map(|frame| count(&frame))
    };
    runs()?;
    client.pause()?;
    // The last frame may still be on its way to the screen.
    std::thread::sleep(Duration::from_millis(200));
    let paused = count(&session.capture()?);
    std::thread::sleep(Duration::from_millis(200));
    ensure!(count(&session.capture()?) == paused, "it runs while paused");
    client.resume()?;
    runs()?;
    Ok(())
}

/// What the game writes in a frame is in the file when the host has run it, and the
/// game goes no further on its own: a pause leaves no write under way.
#[test]
fn a_psp_game_writes_nothing_between_two_frames() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut machine = Machine::load(CORE, FILE_NAME, game(Some(&WRITE)), Vec::new())?;
    let file = machine.save_directory().join(SAVE_FILE);
    let written = || std::fs::metadata(&file).map_or(0, |file| file.len());
    for _ in 0..30 {
        machine.run(1)?;
        let after = written();
        ensure!(after % WRITTEN == 0, "half a write: {after} bytes");
        std::thread::sleep(Duration::from_millis(10));
        ensure!(written() == after, "the game went on");
    }
    ensure!(written() >= 3 * WRITTEN, "it hardly wrote: {}", written());
    Ok(())
}

/// So is what the console's own function saves, which many games save with.
///
/// The console encrypts the data, after 16 bytes to read them with.
#[test]
fn a_save_of_the_console_is_whole_after_its_frame() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut machine = Machine::load(CORE, FILE_NAME, game(Some(&AUTOSAVE)), Vec::new())?;
    let directory = machine.save_directory().join(SAVED);
    for _ in 0..300 {
        machine.run(1)?;
        if directory.exists() {
            let read = |name| std::fs::read(directory.join(name)).context(name);
            let data = read("DATA.BIN")?;
            ensure!(
                data.len() == 16 + SIGNATURE.len(),
                "{} bytes of data",
                data.len()
            );
            ensure!(read("PARAM.SFO")?.starts_with(b"\0PSF"));
            return Ok(());
        }
    }
    bail!("no save")
}

/// The console's own dialogs, which many games save with, are written in letters
/// that Hearth has the core draw from a free font.
#[test]
fn a_dialog_of_the_console_can_be_read() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let cache = tempfile::tempdir()?;
    let mut game = start_game_with(&session, &game(Some(&ASK)), GPU_POWER, Some(cache.path()))?;
    game.connect()?;
    // The question with its answers, and the buttons to press, in pixels of the
    // console.
    let texts = [(150, 105, 180, 60), (180, 255, 130, 16)];
    session
        .capture_until(|frame| texts.iter().all(|&text| has_letters(frame, text)))
        .with_context(|| format!("log:\n{}", game.log()))?;

    // What the core learnt to draw the dialog with is no part of the saves.
    game.signal(Signal::TERM)?;
    ensure!(game.exit_code()? == 0, "log:\n{}", game.log());
    ensure!(
        cache
            .path()
            .join("shaders/HRTH00001.glshadercache")
            .is_file()
    );
    ensure!(!session.save_dir()?.join("core/PSP/SYSTEM/CACHE").exists());
    Ok(())
}

/// Whether some of the rectangle, but not most of it, is white.
fn has_letters(frame: &Frame, (x, y, width, height): (u32, u32, u32, u32)) -> bool {
    let picture = picture();
    let scale = |length: u32| length * picture.width / 480;
    let white = (0..scale(height))
        .flat_map(|row| (0..scale(width)).map(move |column| (column, row)))
        .filter(|(column, row)| {
            let colour = frame.pixel(picture.x + scale(x) + column, picture.y + scale(y) + row);
            colour.iter().all(|&level| level > 0xE0)
        })
        .count();
    let share = white as f32 / (scale(width) * scale(height)) as f32;
    (0.01..0.5).contains(&share)
}
