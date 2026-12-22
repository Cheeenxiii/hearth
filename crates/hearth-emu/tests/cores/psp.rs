//! The PSP test game, written here from MIPS machine code, and its test: an
//! unencrypted program in a `.pbp` file, which draws in the console's frame
//! buffer and keeps a file in its memory stick's save data. No third-party game
//! is stored or downloaded, and the test controls every byte the core sees.
//!
//! The core runs in this process with the options of its manifest, except the
//! renderer: it draws in memory, which needs no rendering context.

use std::ffi::{CString, c_uint};
use std::path::Path;
use std::sync::PoisonError;

use anyhow::{Context, ensure};

use crate::games::{Rgb, SIGNATURE};
use crate::libretro::{
    Core, CoreLibrary, DEVICE_ANALOG, DEVICE_ID_ANALOG_X, DEVICE_ID_JOYPAD_MASK,
    DEVICE_INDEX_ANALOG_LEFT, DEVICE_JOYPAD, Environment, Frame, Frontend, Geometry,
    OptionOverride, PixelFormat, RumbleEffect, Timing,
};
use crate::{SERIAL, core_library, manifest_values};

const CORE: &str = "ppsspp";

/// Width and height of the console's screen in pixels.
const SCREEN: (u32, u32) = (480, 272);

/// The save file in the save directory the host gives the core. It holds the
/// signature alone.
const SAVE_FILE: &str = "PSP/SAVEDATA/HRTH00001/DATA.BIN";

/// The upper half of the screen in a first run, and in one that finds the save.
const FIRST: Rgb = [0xFF, 0, 0];
const AGAIN: Rgb = [0, 0, 0xFF];

/// Where the program is in memory: the start of the memory of games.
const BASE: u32 = 0x0880_4000;

/// Where its parts are from there: the code first, then one stub of two
/// instructions for each function of the system, which the core fills in.
const STUBS: u32 = 0x180;
const PATH: u32 = 0x200;
const DIRECTORY: u32 = 0x230;
const SIGNATURE_AT: u32 = 0x258;
const MODULE: u32 = 0x280;
const LIBRARIES: u32 = 0x2C0;
const FUNCTIONS: u32 = 0x300;
const NAMES: u32 = 0x340;
const SIZE: u32 = 0x400;

/// The system's functions the program calls, by library, in the order of their
/// stubs. A function is known by the start of the SHA-1 of its name.
const IMPORTS: [(&[u8], &[u32]); 3] = [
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
];

/// The program looks for its save, writes it if there is none, then paints the
/// screen for ever: the upper half tells whether it found the save, and the
/// lower half is the state of the controller as a colour, the low byte of the
/// buttons in red, the high one in green and the stick, left to right, in blue.
/// `jal` jumps to a stub, and the instruction after a jump runs before it.
#[rustfmt::skip]
const PROGRAM: [u32; 85] = [
    0x27BD_FFE0, // 000 start: addiu sp, sp, -32
    0x3C04_0880, // 004 lui a0, %hi(path)
    0x3484_4200, // 008 ori a0, a0, %lo(path)
    0x2405_0001, // 00c li a1, 1
    0x0000_3025, // 010 move a2, zero
    0x0E20_1060, // 014 jal open                              ; sceIoOpen(path, read)
    0x3C11_00FF, // 018 lui s1, 0xff                          ; saved: blue
    0x0440_0011, // 01c bltz v0, fresh
    0x0040_8025, // 020 move s0, v0
    0x0200_2025, // 024 move a0, s0
    0x3C05_0880, // 028 lui a1, %hi(buffer)
    0x34A5_4260, // 02c ori a1, a1, %lo(buffer)
    0x2406_0004, // 030 li a2, 4
    0x0E20_1062, // 034 jal read
    0x0000_0000, // 038 nop
    0x0E20_1066, // 03c jal close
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
    0x0E20_1068, // 070 jal mkdir
    0x2411_00FF, // 074 li s1, 255                            ; first run: red
    0x3C04_0880, // 078 lui a0, %hi(path)
    0x3484_4200, // 07c ori a0, a0, %lo(path)
    0x2405_0602, // 080 li a1, 0x602
    0x2406_01FF, // 084 li a2, 0777
    0x0E20_1060, // 088 jal open                              ; sceIoOpen(path, write | create | truncate)
    0x0000_0000, // 08c nop
    0x0040_8025, // 090 move s0, v0
    0x0200_2025, // 094 move a0, s0
    0x3C05_0880, // 098 lui a1, %hi(signature)
    0x34A5_4258, // 09c ori a1, a1, %lo(signature)
    0x2406_0004, // 0a0 li a2, 4
    0x0E20_1064, // 0a4 jal write
    0x0000_0000, // 0a8 nop
    0x0E20_1066, // 0ac jal close
    0x0200_2025, // 0b0 move a0, s0
    0x0000_2025, // 0b4 display: move a0, zero
    0x2405_01E0, // 0b8 li a1, 480
    0x2406_0110, // 0bc li a2, 272
    0x0E20_106A, // 0c0 jal set_mode
    0x0000_0000, // 0c4 nop
    0x3C04_0400, // 0c8 lui a0, 0x400                         ; video memory
    0x2405_0200, // 0cc li a1, 512
    0x2406_0003, // 0d0 li a2, 3
    0x2407_0001, // 0d4 li a3, 1
    0x0E20_106C, // 0d8 jal set_frame                         ; 512 pixels a row, 32 bits, at the next vertical blank
    0x0000_0000, // 0dc nop
    0x0E20_1070, // 0e0 jal sampling
    0x2404_0001, // 0e4 li a0, 1                              ; the stick is read too
    0x3C04_0880, // 0e8 frame: lui a0, %hi(buffer)
    0x3484_4260, // 0ec ori a0, a0, %lo(buffer)
    0x0E20_1072, // 0f0 jal pad
    0x2405_0001, // 0f4 li a1, 1
    0x3C08_0880, // 0f8 lui t0, %hi(buffer)
    0x3508_4260, // 0fc ori t0, t0, %lo(buffer)
    0x9509_0004, // 100 lhu t1, 4(t0)                         ; the buttons
    0x910A_0008, // 104 lbu t2, 8(t0)                         ; the stick, left to right
    0x000A_5400, // 108 sll t2, t2, 16
    0x012A_9025, // 10c or s2, t1, t2
    0x3C08_4400, // 110 lui t0, 0x4400                        ; video memory, not cached
    0x3C09_4404, // 114 lui t1, 0x4404                        ; its row 136
    0x3529_4000, // 118 ori t1, t1, 0x4000
    0x3C0A_4408, // 11c lui t2, 0x4408                        ; its row 272
    0x354A_8000, // 120 ori t2, t2, 0x8000
    0xAD11_0000, // 124 upper: sw s1, 0(t0)
    0x2508_0004, // 128 addiu t0, t0, 4
    0x1509_FFFD, // 12c bne t0, t1, upper
    0x0000_0000, // 130 nop
    0xAD12_0000, // 134 lower: sw s2, 0(t0)
    0x2508_0004, // 138 addiu t0, t0, 4
    0x150A_FFFD, // 13c bne t0, t2, lower
    0x0000_0000, // 140 nop
    0x0E20_106E, // 144 jal vblank
    0x0000_0000, // 148 nop
    0x1000_FFE6, // 14c b frame
    0x0000_0000, // 150 nop
];

fn write_words(target: &mut [u8], words: &[u32]) {
    for (word, bytes) in words.iter().zip(target.chunks_exact_mut(4)) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
}

/// The program as the console has it in memory.
fn image() -> Vec<u8> {
    let mut image = vec![0; SIZE as usize];
    let mut put = |at: u32, bytes: &[u8]| {
        image[at as usize..][..bytes.len()].copy_from_slice(bytes);
    };
    put(PATH, b"ms0:/PSP/SAVEDATA/HRTH00001/DATA.BIN\0");
    put(DIRECTORY, b"ms0:/PSP/SAVEDATA/HRTH00001\0");
    put(SIGNATURE_AT, SIGNATURE);
    put(MODULE + 4, b"hearth");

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

/// The game file: a `.pbp` that holds the program alone, as an ELF file with
/// one segment.
fn pbp() -> Vec<u8> {
    const PBP_HEADER: u32 = 0x28;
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
    elf.extend(image());

    let mut file = vec![0; PBP_HEADER as usize];
    file[..4].copy_from_slice(b"\0PBP");
    let end = PBP_HEADER + elf.len() as u32;
    // Title, icons, pictures and sound: all empty. Then the program, and its data.
    let start = PBP_HEADER;
    write_words(
        &mut file[4..],
        &[
            0x0001_0000,
            start,
            start,
            start,
            start,
            start,
            start,
            start,
            end,
        ],
    );
    file.extend(elf);
    file
}

/// One controller, and the last picture.
#[derive(Default)]
struct Player {
    buttons: u16,
    stick: i16,
    /// The colours at the centres of the upper and lower halves.
    seen: Option<[Rgb; 2]>,
}

impl Frontend for Player {
    fn video_frame(&mut self, frame: Option<Frame<'_>>) {
        let Some(frame) = frame else { return };
        assert_eq!((frame.width, frame.height), SCREEN);
        assert_eq!(frame.format, PixelFormat::Xrgb8888);
        self.seen = Some([1, 3].map(|quarter| {
            let row = (SCREEN.1 * quarter / 4) as usize;
            let pixel = &frame.pixels[row * frame.pitch + SCREEN.0 as usize / 2 * 4..];
            [pixel[2], pixel[1], pixel[0]]
        }));
    }

    fn audio(&mut self, _: &[i16]) {}

    fn poll_input(&mut self) {}

    fn input(&self, port: c_uint, device: c_uint, index: c_uint, id: c_uint) -> i16 {
        match (port, device, index, id) {
            (0, DEVICE_JOYPAD, _, DEVICE_ID_JOYPAD_MASK) => self.buttons.cast_signed(),
            (0, DEVICE_JOYPAD, _, id) => (self.buttons >> id & 1).cast_signed(),
            (0, DEVICE_ANALOG, DEVICE_INDEX_ANALOG_LEFT, DEVICE_ID_ANALOG_X) => self.stick,
            _ => 0,
        }
    }

    fn geometry_changed(&mut self, _: Geometry) {}

    fn timing_changed(&mut self, _: Timing) {}

    fn set_rumble(&mut self, _: c_uint, _: RumbleEffect, _: u16) -> bool {
        false
    }
}

/// Loads the game with `save` as the save directory. `system` is empty, as the
/// host's is.
fn load(file: &Path, save: &Path, system: &Path) -> anyhow::Result<Core> {
    let c_path = |path: &Path| CString::new(path.as_os_str().as_encoded_bytes());
    let options = manifest_values(CORE, "--option")?
        .iter()
        .map(String::as_str)
        .chain([
            "ppsspp_backend=none",
            "ppsspp_software_rendering=enabled",
            "ppsspp_internal_resolution=480x272",
        ])
        .map(str::parse::<OptionOverride>)
        .collect::<Result<_, _>>()
        .map_err(anyhow::Error::msg)?;
    let environment = Environment::new(c_path(save)?, c_path(system)?, options);
    CoreLibrary::open(&core_library(CORE)?, environment)?.load(file, None)
}

/// Runs frames until the screen shows `expected`, for at most `limit` frames.
fn run_until(
    core: &mut Core,
    player: &mut Player,
    expected: [Rgb; 2],
    limit: usize,
) -> anyhow::Result<()> {
    for _ in 0..limit {
        core.run(player);
        if player.seen == Some(expected) {
            return Ok(());
        }
        // The core starts the game on a thread of its own and does not wait for it.
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    anyhow::bail!(
        "expected {expected:02x?} within {limit} frames, saw {:02x?}",
        player.seen
    )
}

/// The RetroPad's buttons in the order of libretro, and the console's button
/// that each presses.
const BUTTONS: [(u16, u16); 12] = [
    (0, 0x4000),  // B: cross
    (1, 0x8000),  // Y: square
    (2, 0x0001),  // Select
    (3, 0x0008),  // Start
    (4, 0x0010),  // up
    (5, 0x0040),  // down
    (6, 0x0080),  // left
    (7, 0x0020),  // right
    (8, 0x2000),  // A: circle
    (9, 0x1000),  // X: triangle
    (10, 0x0100), // L
    (11, 0x0200), // R
];

/// The colour of the lower half.
fn controls(buttons: u16, stick: u8) -> Rgb {
    let [low, high] = buttons.to_le_bytes();
    [low, high, stick]
}

#[test]
fn ppsspp_runs_a_psp_game_and_finds_its_save_again() -> anyhow::Result<()> {
    const CENTRE: u8 = 0x80;

    let _serial = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let directory = tempfile::tempdir()?;
    let [save, system] = ["save", "system"].map(|name| directory.path().join(name));
    std::fs::create_dir(&save)?;
    std::fs::create_dir(&system)?;
    let file = directory.path().join("game.pbp");
    std::fs::write(&file, pbp())?;

    let mut player = Player::default();
    let mut core = load(&file, &save, &system)?;
    let fps = core.av_info().1.fps;
    ensure!((fps - 60.0 / 1.001).abs() < 0.01, "{fps} frames per second");
    run_until(&mut core, &mut player, [FIRST, controls(0, CENTRE)], 600)?;
    let saved = std::fs::read(save.join(SAVE_FILE)).context("the save")?;
    ensure!(saved == SIGNATURE, "the save holds {saved:02x?}");

    for (retropad, console) in BUTTONS {
        player.buttons = 1 << retropad;
        run_until(
            &mut core,
            &mut player,
            [FIRST, controls(console, CENTRE)],
            30,
        )
        .with_context(|| format!("RetroPad button {retropad}"))?;
    }
    player.buttons = 0;
    player.stick = -0x7FFF;
    run_until(&mut core, &mut player, [FIRST, controls(0, 0)], 30).context("stick left")?;
    drop(core);

    let mut player = Player::default();
    let mut core = load(&file, &save, &system)?;
    run_until(&mut core, &mut player, [AGAIN, controls(0, CENTRE)], 600)
}
