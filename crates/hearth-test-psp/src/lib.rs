//! Test support: a PSP game written for the tests in MIPS machine code. It is an unencrypted
//! program on a disc, which draws in the console's frame buffer, plays a tone and keeps a file in
//! the save data of its memory stick. No third-party game is stored or downloaded, and the tests
//! control every byte the core sees.

pub mod disc;

/// Width and height of the console's screen in pixels, which are square.
pub const SCREEN: (u32, u32) = (480, 272);

/// What the save file holds.
pub const SIGNATURE: &[u8; 4] = b"HRTH";

/// The save file in the save directory the host gives the core. It holds the
/// signature alone.
pub const SAVE_FILE: &str = "PSP/SAVEDATA/HRTH00001/DATA.BIN";

/// The upper half of the screen in a first run, and in one that finds the save.
pub const FIRST: [u8; 3] = [0xFF, 0, 0];
pub const AGAIN: [u8; 3] = [0, 0, 0xFF];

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
const LAYERS: u32 = 0x1A00;
const CORNERS: u32 = 0x1A80;
const SIZE: u32 = 0x4980;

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
            0xB287_BD61, // sceGeDrawSync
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
pub struct Change {
    at: u32,
    code: &'static [u32],
}

/// Where the program has opened its new save, where it begins to draw, and where
/// it begins and ends a frame.
const WRITING: u32 = 0x94;
const DISPLAY: u32 = 0xB4;
const FRAME: u32 = 0xFC;
const FRAME_VBLANK: u32 = 0x188;
const FRAME_END: u32 = 0x194;

#[rustfmt::skip]
pub const QUIT: Change = Change { at: DISPLAY, code: &[
    0x0E20_1418, // jal exit
    0x0000_0000, // nop
] };
#[rustfmt::skip]
pub const CRASH: Change = Change { at: DISPLAY, code: &[
    0x0000_0008, // jr zero                                   ; no memory there
    0x0000_0000, // nop
] };

/// The colour of the upper half goes up by one at each frame.
#[rustfmt::skip]
pub const COUNT: Change = Change { at: FRAME_END, code: &[
    0x2631_0001, // addiu s1, s1, 1                           ; runs before the jump to the next frame
] };

/// While Triangle is held, the program draws [`LAYER_COUNT`] layers over the whole screen, each
/// through the ones before, in a part of the video memory that is not shown.
const LAYER_COUNT: u32 = 1000;
#[rustfmt::skip]
pub const HEAVY: Change = Change { at: FRAME_VBLANK, code: &[
    0x3248_1000, // andi t0, s2, 0x1000
    0x1100_0009, // beq t0, zero, wait
    0x0000_0000, // nop
    0x3C04_0880, // lui a0, %hi(layers)
    0x3484_5A00, // ori a0, a0, %lo(layers)
    0x0000_2825, // move a1, zero
    0x2406_FFFF, // li a2, -1
    0x0E20_1422, // jal draw
    0x0000_3825, // move a3, zero
    0x0E20_1424, // jal drawn                                 ; waits for the graphics processor
    0x0000_2025, // move a0, zero
    0x0E20_140E, // wait: jal vblank
    0x0000_0000, // nop
    0x1000_FFCF, // b frame
    0x0000_0000, // nop
] };

/// The program asks a question in a dialog of the console, which draws where the
/// graphics processor was last told to.
#[rustfmt::skip]
pub const ASK: Change = Change { at: FRAME, code: &[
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
pub const WRITTEN: u64 = 0x40_0000;
#[rustfmt::skip]
pub const WRITE: Change = Change { at: WRITING, code: &[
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
pub const SAVED: &str = "PSP/SAVEDATA/HRTH00001AUTO";
#[rustfmt::skip]
pub const AUTOSAVE: Change = Change { at: FRAME, code: &[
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
    let layers = [
        0x9C08_8000, // after the picture in video memory
        0x9D04_0200, // 512 pixels a row
        0xD200_0003, // 32 bits
        0x1500_0000, // from (0, 0)
        0x1604_3DDF, // up to (479, 271)
        0xD400_0000,
        0xD504_3DDF,
        0x2100_0001, // blended
        0xDF00_0032, // by the alpha of what is drawn
        0x5500_80FF, // its colour
        0x5800_0010, // its alpha
        0x1280_0100, // corners in pixels, in 16 bits
        0x1008_0000,
        0x0100_0000 | (BASE + CORNERS) & 0xFF_FFFF,
        0x0406_0000 | (2 * LAYER_COUNT), // rectangles
        0x0F00_0000,                     // finish
        0x0C00_0000,                     // end
    ];
    put(LAYERS, &layers.map(u32::to_le_bytes).concat());
    for layer in 0..LAYER_COUNT {
        let corners = [0_u16, 0, 0, SCREEN.0 as u16, SCREEN.1 as u16, 0];
        put(
            CORNERS + 12 * layer,
            &corners.map(u16::to_le_bytes).concat(),
        );
    }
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
pub fn game(change: Option<&Change>) -> Vec<u8> {
    disc::cso(&program(change))
}

/// The program as an ELF file with one segment.
pub fn program(change: Option<&Change>) -> Vec<u8> {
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
