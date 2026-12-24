//! The Nintendo 3DS test game, written here from ARM machine code, and its tests:
//! a decrypted executable image (`.cxi`), which the core runs as an installed title, with
//! save data of its own. No third-party game is stored or downloaded, and the
//! test controls every byte the core sees.
//!
//! Each screen shows two colours, one per half. The upper half of the upper
//! screen tells a first run from one that finds the signature in the title's
//! save data, its lower half shows a stripe for each button held, and the lower
//! screen shows the touched cell in white.

use std::os::unix::process::ExitStatusExt as _;

use anyhow::{Context as _, ensure};
use hearth_games::GameButton;
use rustix::process::Signal;

use crate::controls::{self, Control};
use crate::games::{Rgb, SIGNATURE};
use crate::machine::Machine;
use crate::support::harness::{self, Frame, Game, Launch, Session, wait_until};
use crate::video::layout::{self, Rect};
use crate::video::split::Split;
use crate::{
    SERIAL, core_library, environment_warnings, game_loaded_field, manifest_arguments,
    manifest_screens,
};

pub const CORE: &str = "azahar";

/// Name of the game file; its extension tells the core the format.
const FILE_NAME: &str = "game.cxi";

/// Width and height of the upper screen in pixels.
const UPPER: (u32, u32) = (400, 240);

/// Width and height of the lower screen in pixels.
const LOWER: (u32, u32) = (320, 240);

/// The power of a GPU, as the shell gives it to the game host, that draws two
/// times the console's screens, which covers half the output each.
const GPU_POWER: &str = "1638";

/// Width in pixels of the stripe of one button on the upper screen.
const STRIPE: u32 = 8;

/// Width and height of a cell of the lower screen in pixels.
const CELL: u32 = 32;

/// The cell of the lower screen that the pixel (x, y) is in, by column and row.
fn cell((x, y): (u32, u32)) -> (u32, u32) {
    (x / CELL, y / CELL)
}

/// The save file in the save directory the host gives the core. It holds the
/// signature alone.
const SAVE_FILE: &str = "Azahar/sdmc/Nintendo 3DS/00000000000000000000000000000000/\
    00000000000000000000000000000000/title/00040000/0ff3ff00/data/00000001/save";

const RED: Rgb = [0xFF, 0, 0];
const GREEN: Rgb = [0, 0xFF, 0];
const BLUE: Rgb = [0, 0, 0xFF];
const CYAN: Rgb = [0, 0xFF, 0xFF];
const YELLOW: Rgb = [0xFF, 0xFF, 0];
const MAGENTA: Rgb = [0xFF, 0, 0xFF];
const WHITE: Rgb = [0xFF, 0xFF, 0xFF];

/// What the game shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Picture {
    /// Whether the game found the signature in its save data when it started.
    saved: bool,
    /// The buttons held, with the console's bits: those of its main button
    /// register, the Circle Pad's directions included, and those a New 3DS
    /// adds, ZL, ZR and the C-stick's directions.
    buttons: u32,
    /// A pixel of the cell of the lower screen that is touched.
    touched: Option<(u32, u32)>,
}

impl Picture {
    /// The colour of a pixel of the upper screen.
    fn upper(&self, x: u32, y: u32) -> Rgb {
        let held = self.buttons.checked_shr(x / STRIPE).unwrap_or(0) & 1 == 1;
        match (y < UPPER.1 / 2, self.saved, held) {
            (true, false, _) => RED,
            (true, true, _) => GREEN,
            (false, _, false) => BLUE,
            (false, _, true) => CYAN,
        }
    }

    /// The colour of a pixel of the lower screen.
    fn lower(&self, x: u32, y: u32) -> Rgb {
        if self.touched.map(cell) == Some(cell((x, y))) {
            WHITE
        } else if y < LOWER.1 / 2 {
            YELLOW
        } else {
            MAGENTA
        }
    }

    /// What the game shows on two screens whose pixels are `upper` and
    /// `lower`, or an error if a pixel is not one it draws.
    fn read(
        upper: impl Fn(u32, u32) -> Rgb,
        lower: impl Fn(u32, u32) -> Rgb,
    ) -> anyhow::Result<Picture> {
        let picture = Picture {
            saved: upper(0, 0) == GREEN,
            buttons: (0..u32::BITS)
                .filter(|button| upper(button * STRIPE, UPPER.1 - 1) == CYAN)
                .fold(0, |buttons, button| buttons | 1 << button),
            touched: pixels(LOWER).find(|&(x, y)| lower(x, y) == WHITE),
        };
        for (x, y) in pixels(UPPER) {
            let (seen, expected) = (upper(x, y), picture.upper(x, y));
            ensure!(
                seen == expected,
                "{seen:x?} at {x}, {y} of the upper screen"
            );
        }
        for (x, y) in pixels(LOWER) {
            let (seen, expected) = (lower(x, y), picture.lower(x, y));
            ensure!(
                seen == expected,
                "{seen:x?} at {x}, {y} of the lower screen"
            );
        }
        Ok(picture)
    }
}

/// The pixels of a screen of `size`, row by row.
fn pixels((width, height): (u32, u32)) -> impl Iterator<Item = (u32, u32)> {
    (0..height).flat_map(move |y| (0..width).map(move |x| (x, y)))
}

/// The title: an application (0x00040000) with a number of its own.
const PROGRAM_ID: u64 = 0x0004_0000_0FF3_FF00;

/// Size of a memory page, and of each of the program's three segments.
const PAGE: usize = 0x1000;

/// Where the segments go in memory: code, constants, variables. The last two
/// are empty pages: the program keeps its constants in its code.
const SEGMENTS: [u32; 3] = [0x0010_0000, 0x0010_1000, 0x0010_2000];

const STACK_SIZE: u32 = 0x4000;
const SAVE_DATA_SIZE: u64 = 0x2_0000;

/// The unit in which the header gives offsets and sizes.
const MEDIA_UNIT: usize = 0x200;

/// Where the parts of the file start.
const EXTENDED_HEADER: usize = 0x200;
const FILE_SYSTEM: usize = 0xA00;
const FILE_SYSTEM_HEADER: usize = 0x200;

/// The program keeps the signature in its save data, has the sound processor
/// play a tone, then paints both screens into video memory for ever. In r4 and
/// r6 it holds sessions, in r7 the colour that tells whether it found the
/// signature, in r8 the state of the buttons and the touch screen, and in r11
/// its thread's command buffer.
#[rustfmt::skip]
const PROGRAM: [u32; 344] = [
    0xEE1D_BF70, // 000 start: mrc p15, 0, r11, c13, c0, 3
    0xE28B_B080, // 004 add r11, r11, #0x80                    ; the command buffer of this thread
    0xE28F_1E3D, // 008 adr r1, port
    0xEF00_002D, // 00c svc 0x2d                               ; ConnectToPort
    0xE1A0_6001, // 010 mov r6, r1                             ; srv:
    0xE59F_038C, // 014 ldr r0, =0x00010002                    ; RegisterClient(process id)
    0xE3A0_1020, // 018 mov r1, #0x20
    0xE58B_1004, // 01c str r1, [r11, #4]
    0xE1A0_1006, // 020 mov r1, r6
    0xEB00_00DA, // 024 bl send
    0xE28F_5FEE, // 028 adr r5, fs                             ; the save data first: the game keeps its signature there
    0xEB00_00B3, // 02c bl service
    0xE1A0_4000, // 030 mov r4, r0                             ; fs:USER
    0xE59F_0370, // 034 ldr r0, =0x08010002                    ; Initialize(process id)
    0xE3A0_1020, // 038 mov r1, #0x20
    0xE58B_1004, // 03c str r1, [r11, #4]
    0xE1A0_1004, // 040 mov r1, r4
    0xEB00_00D2, // 044 bl send
    0xEB00_00B6, // 048 bl archive
    0xE350_0000, // 04c cmp r0, #0
    0x0A00_0003, // 050 beq opened
    0xE28F_0E3D, // 054 adr r0, format                         ; no save data yet: FormatThisUserSaveData
    0xE1A0_1004, // 058 mov r1, r4
    0xEB00_00BF, // 05c bl call
    0xEB00_00B0, // 060 bl archive
    0xE28B_1008, // 064 opened: add r1, r11, #8
    0xE891_000C, // 068 ldmia r1, {r2, r3}                     ; the archive
    0xE28F_0FF5, // 06c adr r0, open
    0xE890_0003, // 070 ldmia r0, {r0, r1}
    0xE58B_1004, // 074 str r1, [r11, #4]
    0xE28B_5008, // 078 add r5, r11, #8
    0xE885_000C, // 07c stmia r5, {r2, r3}
    0xE28F_1FF2, // 080 adr r1, open_rest
    0xE891_002E, // 084 ldmia r1, {r1, r2, r3, r5}
    0xE28B_9010, // 088 add r9, r11, #16
    0xE8A9_002E, // 08c stmia r9!, {r1, r2, r3, r5}
    0xE59F_1318, // 090 ldr r1, =(6 << 14 | 2)
    0xE28F_2D11, // 094 adrl r2, name
    0xE1A0_0000, // 098
    0xE889_0006, // 09c stmia r9, {r1, r2}
    0xE1A0_1004, // 0a0 mov r1, r4
    0xEB00_00BA, // 0a4 bl send                                ; OpenFile("/save", read, write, create)
    0xE59B_500C, // 0a8 ldr r5, [r11, #12]
    0xE24D_D008, // 0ac sub sp, sp, #8
    0xE3A0_0000, // 0b0 mov r0, #0
    0xE58D_0000, // 0b4 str r0, [sp]
    0xE28F_0E3A, // 0b8 adr r0, read
    0xEB00_00A0, // 0bc bl file                                ; Read(0, 4 bytes)
    0xE59D_0000, // 0c0 ldr r0, [sp]
    0xE59F_1408, // 0c4 ldr r1, signature
    0xE150_0001, // 0c8 cmp r0, r1
    0x059F_72E0, // 0cc ldreq r7, =0x00ff00ff                  ; saved: green
    0x0A00_0003, // 0d0 beq close
    0xE58D_1000, // 0d4 str r1, [sp]
    0xE28F_0FE5, // 0d8 adr r0, write
    0xEB00_0098, // 0dc bl file                                ; Write(0, 4 bytes, flushed)
    0xE59F_72D0, // 0e0 ldr r7, =0xff0000ff                    ; first run: red
    0xE59F_02D0, // 0e4 close: ldr r0, =0x08080000             ; Close
    0xE1A0_1005, // 0e8 mov r1, r5
    0xEB00_00A8, // 0ec bl send
    0xE28F_5FBF, // 0f0 adr r5, hid
    0xEB00_0081, // 0f4 bl service
    0xE1A0_1000, // 0f8 mov r1, r0
    0xE3A0_080A, // 0fc ldr r0, =0x000a0000                    ; GetIPCHandles
    0xEB00_00A3, // 100 bl send
    0xE59B_000C, // 104 ldr r0, [r11, #12]
    0xE3A0_1201, // 108 mov r1, #0x10000000
    0xE1A0_8001, // 10c mov r8, r1
    0xE3A0_2001, // 110 mov r2, #1
    0xE3A0_3201, // 114 mov r3, #0x10000000
    0xEF00_001F, // 118 svc 0x1f                               ; MapMemoryBlock: the state of the buttons and the touch screen
    0xE28F_5FB7, // 11c adr r5, irrst
    0xEB00_0076, // 120 bl service
    0xE1A0_4000, // 124 mov r4, r0
    0xE59F_0290, // 128 ldr r0, =0x00020080                    ; Initialize(8 ms, the stick as directions)
    0xE3A0_1008, // 12c mov r1, #8
    0xE58B_1004, // 130 str r1, [r11, #4]
    0xE3A0_1000, // 134 mov r1, #0
    0xE58B_1008, // 138 str r1, [r11, #8]
    0xE1A0_1004, // 13c mov r1, r4
    0xEB00_0093, // 140 bl send
    0xE1A0_1004, // 144 mov r1, r4
    0xE3A0_0801, // 148 mov r0, #0x00010000                    ; GetIPCHandles
    0xEB00_0090, // 14c bl send
    0xE59B_000C, // 150 ldr r0, [r11, #12]
    0xE288_1A01, // 154 add r1, r8, #0x1000
    0xE3A0_2001, // 158 mov r2, #1
    0xE3A0_3201, // 15c mov r3, #0x10000000
    0xEF00_001F, // 160 svc 0x1f                               ; MapMemoryBlock: the state of ZL, ZR and the C-stick
    0xE28F_5E2A, // 164 adr r5, gsp
    0xEB00_0064, // 168 bl service
    0xE1A0_4000, // 16c mov r4, r0
    0xE59F_024C, // 170 ldr r0, =0x00160042                    ; AcquireRight(this process)
    0xE3A0_1000, // 174 mov r1, #0
    0xE58B_1004, // 178 str r1, [r11, #4]
    0xE58B_1008, // 17c str r1, [r11, #8]
    0xE59F_1240, // 180 ldr r1, =0xffff8001
    0xE58B_100C, // 184 str r1, [r11, #12]
    0xE1A0_1004, // 188 mov r1, r4
    0xEB00_0080, // 18c bl send
    0xEB00_0028, // 190 bl paint
    0xE28F_0E2F, // 194 adr r0, upper                          ; SetBufferSwap, for each screen
    0xE1A0_1004, // 198 mov r1, r4
    0xEB00_006F, // 19c bl call
    0xE28F_0FC2, // 1a0 adr r0, lower
    0xE1A0_1004, // 1a4 mov r1, r4
    0xEB00_006C, // 1a8 bl call
    0xE59F_0218, // 1ac ldr r0, =0x000b0040                    ; SetLcdForceBlack(false)
    0xE3A0_1000, // 1b0 mov r1, #0
    0xE58B_1004, // 1b4 str r1, [r11, #4]
    0xE1A0_1004, // 1b8 mov r1, r4
    0xEB00_0074, // 1bc bl send
    0xE28F_5FC7, // 1c0 adr r5, dsp
    0xEB00_004D, // 1c4 bl service
    0xE1A0_4000, // 1c8 mov r4, r0
    0xE28F_0FC7, // 1cc adr r0, pipe                           ; WriteProcessPipe(audio, 4 bytes, 0: start)
    0xE28F_1C03, // 1d0 adr r1, empty
    0xE58B_1010, // 1d4 str r1, [r11, #16]
    0xE1A0_1004, // 1d8 mov r1, r4
    0xEB00_005F, // 1dc bl call
    0xE3A0_041F, // 1e0 mov r0, #0x1f000000                    ; a square wave of 511 Hz, in video memory too
    0xE280_0602, // 1e4 add r0, r0, #0x200000
    0xE3A0_1000, // 1e8 mov r1, #0
    0xE3A0_2A02, // 1ec tone: mov r2, #0x2000
    0xE311_0020, // 1f0 tst r1, #32
    0x1262_2000, // 1f4 rsbne r2, r2, #0
    0xE0C0_20B2, // 1f8 strh r2, [r0], #2
    0xE281_1001, // 1fc add r1, r1, #1
    0xE351_0D0A, // 200 cmp r1, #640
    0x1AFF_FFF8, // 204 bne tone
    0xE59F_01C0, // 208 ldr r0, =0x1ff50000                    ; what the sound processor reads for a frame
    0xE28F_1FBB, // 20c adr r1, sound
    0xE3A0_500C, // 210 mov r5, #12
    0xE8B1_000C, // 214 settings: ldmia r1!, {r2, r3}
    0xE780_3002, // 218 str r3, [r0, r2]
    0xE255_5001, // 21c subs r5, r5, #1
    0x1AFF_FFFB, // 220 bne settings
    0xE59F_01A8, // 224 loop: ldr r0, =8000000
    0xE3A0_1000, // 228 mov r1, #0
    0xEF00_000A, // 22c svc 0x0a                               ; SleepThread(8 ms)
    0xEB00_0000, // 230 bl paint
    0xEAFF_FFFA, // 234 b loop
    // Draws both screens. Rows of memory are columns of the screen, bottom pixel first.
    0xE92D_4030, // 238 paint: push {r4, r5, lr}
    0xE3A0_041F, // 23c mov r0, #0x1f000000                    ; the upper screen, in video memory
    0xE598_401C, // 240 ldr r4, [r8, #0x1c]                    ; the buttons
    0xE288_5A01, // 244 add r5, r8, #0x1000
    0xE595_1010, // 248 ldr r1, [r5, #0x10]
    0xE085_1201, // 24c add r1, r5, r1, lsl #4
    0xE591_1018, // 250 ldr r1, [r1, #0x18]
    0xE184_4001, // 254 orr r4, r4, r1                         ; with ZL, ZR and the C-stick
    0xE3A0_3000, // 258 mov r3, #0
    0xE1A0_21A3, // 25c upper_column: lsr r2, r3, #3           ; one button for each 8 columns
    0xE1A0_2234, // 260 lsr r2, r4, r2
    0xE312_0001, // 264 tst r2, #1
    0x059F_2168, // 268 ldreq r2, =0x0000ffff                  ; released: blue
    0x13E0_24FF, // 26c ldrne r2, =0x00ffffff                  ; held: cyan
    0xE3A0_10F0, // 270 mov r1, #240
    0xE351_0078, // 274 upper_pixel: cmp r1, #120
    0xC480_2004, // 278 strgt r2, [r0], #4
    0xD480_7004, // 27c strle r7, [r0], #4
    0xE251_1001, // 280 subs r1, r1, #1
    0x1AFF_FFFA, // 284 bne upper_pixel
    0xE283_3001, // 288 add r3, r3, #1
    0xE353_0E19, // 28c cmp r3, #400
    0x1AFF_FFF1, // 290 bne upper_column
    0xE598_10B8, // 294 ldr r1, [r8, #0xb8]                    ; the latest touch
    0xE088_1181, // 298 add r1, r8, r1, lsl #3
    0xE281_10C8, // 29c add r1, r1, #0xc8
    0xE1D1_40B0, // 2a0 ldrh r4, [r1]
    0xE1D1_50B2, // 2a4 ldrh r5, [r1, #2]
    0xE591_1004, // 2a8 ldr r1, [r1, #4]
    0xE1A0_42A4, // 2ac lsr r4, r4, #5                         ; its cell
    0xE1A0_52A5, // 2b0 lsr r5, r5, #5
    0xE311_0001, // 2b4 tst r1, #1
    0x03E0_4000, // 2b8 mvneq r4, #0                           ; none
    0xE3A0_041F, // 2bc mov r0, #0x1f000000
    0xE280_0601, // 2c0 add r0, r0, #0x100000                  ; the lower screen
    0xE3A0_3000, // 2c4 mov r3, #0
    0xE3A0_10EF, // 2c8 lower_column: mov r1, #239
    0xE351_0078, // 2cc lower_pixel: cmp r1, #120
    0xB3E0_2CFF, // 2d0 ldrlt r2, =0xffff00ff                  ; yellow
    0xA3E0_28FF, // 2d4 ldrge r2, =0xff00ffff                  ; magenta
    0xE154_02A3, // 2d8 cmp r4, r3, lsr #5
    0x0155_02A1, // 2dc cmpeq r5, r1, lsr #5
    0x03E0_2000, // 2e0 mvneq r2, #0                           ; white
    0xE480_2004, // 2e4 str r2, [r0], #4
    0xE251_1001, // 2e8 subs r1, r1, #1
    0x5AFF_FFF6, // 2ec bpl lower_pixel
    0xE283_3001, // 2f0 add r3, r3, #1
    0xE353_0D05, // 2f4 cmp r3, #320
    0x1AFF_FFF2, // 2f8 bne lower_column
    0xE8BD_8030, // 2fc pop {r4, r5, pc}
    // GetServiceHandle of the name at r5: the handle in r0.
    0xE52D_E004, // 300 service: push {lr}
    0xE895_000E, // 304 ldmia r5, {r1, r2, r3}
    0xE3A0_5000, // 308 mov r5, #0
    0xE28B_0004, // 30c add r0, r11, #4
    0xE880_002E, // 310 stmia r0, {r1, r2, r3, r5}
    0xE59F_00C0, // 314 ldr r0, =0x00050100
    0xE1A0_1006, // 318 mov r1, r6
    0xEB00_001C, // 31c bl send
    0xE59B_000C, // 320 ldr r0, [r11, #12]
    0xE49D_F004, // 324 pop {pc}
    // OpenArchive(SaveData, empty path) on fs:USER.
    0xE52D_E004, // 328 archive: push {lr}
    0xE28F_00E4, // 32c adr r0, save_data
    0xE28F_1E1A, // 330 adr r1, empty
    0xE58B_1014, // 334 str r1, [r11, #20]
    0xE1A0_1004, // 338 mov r1, r4
    0xEB00_0007, // 33c bl call
    0xE49D_F004, // 340 pop {pc}
    // Reads or writes the four bytes on the stack with the request at r0, on the file r5.
    0xE52D_E004, // 344 file: push {lr}
    0xE28D_1004, // 348 add r1, sp, #4
    0xE58B_1014, // 34c str r1, [r11, #20]                     ; the buffer of Read, then of Write
    0xE58B_1018, // 350 str r1, [r11, #24]
    0xE1A0_1005, // 354 mov r1, r5
    0xEB00_0000, // 358 bl call
    0xE49D_F004, // 35c pop {pc}
    // Sends the request at r0, whose first word is its header, to the session r1.
    0xE92D_4010, // 360 call: push {r4, lr}
    0xE490_2004, // 364 ldr r2, [r0], #4
    0xE1A0_3322, // 368 lsr r3, r2, #6
    0xE203_303F, // 36c and r3, r3, #0x3f                      ; its normal parameters
    0xE312_003F, // 370 tst r2, #0x3f
    0x1283_3001, // 374 addne r3, r3, #1                       ; and the descriptor of its buffer
    0xE28B_4004, // 378 add r4, r11, #4
    0xE490_C004, // 37c copy: ldr r12, [r0], #4
    0xE484_C004, // 380 str r12, [r4], #4
    0xE253_3001, // 384 subs r3, r3, #1
    0x1AFF_FFFB, // 388 bne copy
    0xE1A0_0002, // 38c mov r0, r2
    0xE8BD_4010, // 390 pop {r4, lr}
    // Sends the command buffer with the header r0 to the session r1: the result in r0.
    0xE58B_0000, // 394 send: str r0, [r11]
    0xE1A0_0001, // 398 mov r0, r1
    0xEF00_0032, // 39c svc 0x32                               ; SendSyncRequest
    0xE59B_0004, // 3a0 ldr r0, [r11, #4]
    0xE12F_FF1E, // 3a4 bx lr
    0x0001_0002, // 3a8 .pool
    0x0801_0002, // 3ac
    0x0001_8002, // 3b0
    0x00FF_00FF, // 3b4
    0xFF00_00FF, // 3b8
    0x0808_0000, // 3bc
    0x0002_0080, // 3c0
    0x0016_0042, // 3c4
    0xFFFF_8001, // 3c8
    0x000B_0040, // 3cc
    0x1FF5_0000, // 3d0
    0x007A_1200, // 3d4
    0x0000_FFFF, // 3d8
    0x0005_0100, // 3dc
    0x3A76_7273, // 3e0 port: .asciz "srv:"
    0x0000_0000, // 3e4
    0x553A_7366, // 3e8 fs: .ascii "fs:USER\0"
    0x0052_4553, // 3ec
    0x0000_0007, // 3f0 .word 7
    0x3A64_6968, // 3f4 hid: .ascii "hid:USER"
    0x5245_5355, // 3f8
    0x0000_0008, // 3fc .word 8
    0x723A_7269, // 400 irrst: .ascii "ir:rst\0\0"
    0x0000_7473, // 404
    0x0000_0006, // 408 .word 6
    0x3A70_7367, // 40c gsp: .ascii "gsp::Gpu"
    0x7570_473A, // 410
    0x0000_0008, // 414 .word 8
    0x080C_00C2, // 418 save_data: .word 0x080c00c2, 4, 1, 1, 1 << 14 | 2
    0x0000_0004, // 41c
    0x0000_0001, // 420
    0x0000_0001, // 424
    0x0000_4002, // 428
    0x080F_0180, // 42c format: .word 0x080f0180, 16, 1, 1, 1, 1, 0
    0x0000_0010, // 430
    0x0000_0001, // 434
    0x0000_0001, // 438
    0x0000_0001, // 43c
    0x0000_0001, // 440
    0x0000_0000, // 444
    0x0802_01C2, // 448 open: .word 0x080201c2, 0
    0x0000_0000, // 44c
    0x0000_0003, // 450 open_rest: .word 3, 6, 7, 0
    0x0000_0006, // 454
    0x0000_0007, // 458
    0x0000_0000, // 45c
    0x0802_00C2, // 460 read: .word 0x080200c2, 0, 0, 4, 4 << 4 | 0xc
    0x0000_0000, // 464
    0x0000_0000, // 468
    0x0000_0004, // 46c
    0x0000_004C, // 470
    0x0803_0102, // 474 write: .word 0x08030102, 0, 0, 4, 1, 4 << 4 | 0xa
    0x0000_0000, // 478
    0x0000_0000, // 47c
    0x0000_0004, // 480
    0x0000_0001, // 484
    0x0000_004A, // 488
    0x0005_0200, // 48c upper: .word 0x00050200, 0, 0, 0x1f000000, 0x1f000000, 960, 0x40, 0, 0
    0x0000_0000, // 490
    0x0000_0000, // 494
    0x1F00_0000, // 498
    0x1F00_0000, // 49c
    0x0000_03C0, // 4a0
    0x0000_0040, // 4a4
    0x0000_0000, // 4a8
    0x0000_0000, // 4ac
    0x0005_0200, // 4b0 lower: .word 0x00050200, 1, 0, 0x1f100000, 0x1f100000, 960, 0, 0, 0
    0x0000_0001, // 4b4
    0x0000_0000, // 4b8
    0x1F10_0000, // 4bc
    0x1F10_0000, // 4c0
    0x0000_03C0, // 4c4
    0x0000_0000, // 4c8
    0x0000_0000, // 4cc
    0x0000_0000, // 4d0
    0x4854_5248, // 4d4 signature: .ascii "HRTH"
    0x0000_0000, // 4d8 empty: .word 0
    0x7661_732F, // 4dc name: .asciz "/save"
    0x0000_0065, // 4e0
    0x3A70_7364, // 4e4 dsp: .ascii "dsp::DSP"
    0x5053_443A, // 4e8
    0x0000_0008, // 4ec .word 8
    0x000D_0082, // 4f0 pipe: .word 0x000d0082, 2, 4, 4 << 14 | 1 << 10 | 2
    0x0000_0002, // 4f4
    0x0000_0004, // 4f8
    0x0001_0402, // 4fc
    // Where each word goes, and its value. Halves of the addresses and lengths are swapped.
    0x0000_2860, // 500 sound: .word 0x2860, 1 << 16           ; the volume changes
    0x0001_0000, // 504
    0x0000_2864, // 508 .word 0x2864, 0x3f800000               ; to 1
    0x3F80_0000, // 50c
    0x0000_3D28, // 510 .word 0x3d28, 0x3f800000               ; the first voice, at 1 on the left
    0x3F80_0000, // 514
    0x0000_3D2C, // 518 .word 0x3d2c, 0x3f800000               ; and on the right
    0x3F80_0000, // 51c
    0x0000_3D58, // 520 .word 0x3d58, 0x3f800000               ; at the console's own rate
    0x3F80_0000, // 524
    0x0000_3DC4, // 528 .word 0x3dc4, 1                        ; on
    0x0000_0001, // 52c
    0x0000_3DD0, // 530 .word 0x3dd0, 0x1820                   ; where the wave is, for the sound processor
    0x0000_1820, // 534
    0x0000_3DD4, // 538 .word 0x3dd4, 640 << 16                ; samples
    0x0280_0000, // 53c
    0x0000_3DD8, // 540 .word 0x3dd8, 1 | 1 << 2               ; mono, of 16 bits
    0x0000_0005, // 544
    0x0000_3DE0, // 548 .word 0x3de0, 1 << 16 | 2              ; buffer 1, for ever
    0x0001_0002, // 54c
    0x0000_3D24, // 550 .word 0x3d24, 0x42050003               ; all of it changes
    0x4205_0003, // 554
    0x0000_7FFC, // 558 .word 0x7ffc, 1 << 16                  ; frame 1
    0x0001_0000, // 55c
];

/// Where the program jumps back to its loop, after it painted.
const LOOP_END: usize = 0x234;

/// System calls that end the program: ExitProcess, and Break, which a game
/// makes when it finds that it went wrong.
const EXIT: u32 = 0xEF00_0003;
const BREAK: u32 = 0xEF00_003C;

/// The game, which ends with the system call `end` once it has painted.
fn ending(end: u32) -> Vec<u8> {
    let mut image = cxi();
    write_words(
        &mut image[FILE_SYSTEM + FILE_SYSTEM_HEADER + LOOP_END..],
        &[end],
    );
    image
}

/// The game without its program.
fn hollow() -> Vec<u8> {
    let mut image = cxi();
    image[FILE_SYSTEM..][..8].copy_from_slice(b"nothing\0");
    image
}

/// The executable image: a header, the extended header that describes the
/// program to the console's loader, and a file system that holds the program
/// alone. Its signatures and hashes stay empty: the core does not check them.
fn cxi() -> Vec<u8> {
    let size = SEGMENTS.len() * PAGE;
    let mut image = vec![0; FILE_SYSTEM + FILE_SYSTEM_HEADER + size];
    let units = |bytes: usize| (bytes / MEDIA_UNIT) as u32;

    let header = &mut image[..EXTENDED_HEADER];
    header[0x100..0x104].copy_from_slice(b"NCCH");
    write_words(
        &mut header[0x104..],
        &[units(FILE_SYSTEM + FILE_SYSTEM_HEADER + size)],
    );
    write_long(&mut header[0x108..], PROGRAM_ID); // title
    header[0x112] = 2; // version of the format: an application
    write_long(&mut header[0x118..], PROGRAM_ID);
    header[0x150..0x15A].copy_from_slice(b"CTR-P-HRTH");
    write_words(&mut header[0x180..], &[0x400]); // size of the extended header's first half
    header[0x18C] = 1; // for every model
    header[0x18D] = 3; // an executable with data
    header[0x18F] = 0b110; // no mounted data, no encryption
    write_words(
        &mut header[0x1A0..],
        &[
            units(FILE_SYSTEM),
            units(FILE_SYSTEM_HEADER + size),
            1, // units of the file system covered by its hash
        ],
    );

    write_extended_header(&mut image[EXTENDED_HEADER..FILE_SYSTEM]);

    let files = &mut image[FILE_SYSTEM..];
    files[..5].copy_from_slice(b".code");
    write_words(&mut files[0x0C..], &[size as u32]);
    write_words(&mut files[FILE_SYSTEM_HEADER..], &PROGRAM);
    image
}

fn write_extended_header(header: &mut [u8]) {
    header[..6].copy_from_slice(b"hearth");
    for (index, address) in SEGMENTS.into_iter().enumerate() {
        write_words(
            &mut header[0x10 + index * 0x10..],
            &[address, 1, PAGE as u32],
        );
    }
    write_words(&mut header[0x1C..], &[STACK_SIZE]);
    write_long(&mut header[0x1C0..], SAVE_DATA_SIZE);
    write_long(&mut header[0x1C8..], PROGRAM_ID);

    let rights = &mut header[0x200..0x400];
    write_long(rights, PROGRAM_ID);
    write_words(&mut rights[0x08..], &[2]); // version of the kernel
    rights[0x0F] = 0x30; // priority of the main thread
    for (index, service) in [
        b"fs:USER\0",
        b"hid:USER",
        b"ir:rst\0\0",
        b"gsp::Gpu",
        b"dsp::DSP",
    ]
    .iter()
    .enumerate()
    {
        rights[0x50 + index * 8..][..8].copy_from_slice(*service);
    }
    // The kernel's rights, whose unused entries are all ones.
    let kernel = &mut rights[0x170..0x1E0];
    kernel.fill(0xFF);
    write_words(
        kernel,
        &[
            0xF0FF_FFFF, // every system call: 24 for each entry
            0xF1FF_FFFF,
            0xF2FF_FFFF,
            0xF3FF_FFFF,
            0xF4FF_FFFF,
            0xF5FF_FFFF,
            0xFE00_0200, // 512 handles
            0xFF81_F000, // video memory, from 0x1F000000
            0xFF81_F600, // to 0x1F600000
            0xFF81_FF00, // the memory of the sound processor, from 0x1FF00000
            0xFF81_FF80, // to 0x1FF80000
            0xFC00_022C, // version of the kernel: 2.44
            0xFF00_0100, // memory of an application
        ],
    );
    // The second copy, which the console compares with the first.
    header.copy_within(0x200..0x400, 0x600);
}

fn write_long(target: &mut [u8], value: u64) {
    target[..8].copy_from_slice(&value.to_le_bytes());
}

fn write_words(target: &mut [u8], words: &[u32]) {
    for (word, bytes) in words.iter().zip(target.chunks_exact_mut(4)) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
}

/// Every control of the player's controller, and the buttons of
/// [`Picture::buttons`] it presses: A, B, Select, Start, right, left, up, down,
/// R, L, X, Y from bit 0, ZL and ZR at bits 14 and 15, then the right, left, up and
/// down of the C-stick from bit 24, and those of the Circle Pad.
pub const CONTROLS: [(Control, u32); 24] = [
    (controls::EAST, 0x001),
    (controls::SOUTH, 0x002),
    (controls::SELECT, 0x004),
    (controls::START, 0x008),
    (controls::RIGHT, 0x010),
    (controls::LEFT, 0x020),
    (controls::UP, 0x040),
    (controls::DOWN, 0x080),
    (controls::R1, 0x100),
    (controls::L1, 0x200),
    (controls::NORTH, 0x400),
    (controls::WEST, 0x800),
    (controls::L2, 0x4000),
    (controls::R2, 0x8000),
    (controls::RIGHT_STICK_RIGHT, 0x0100_0000),
    (controls::RIGHT_STICK_LEFT, 0x0200_0000),
    (controls::RIGHT_STICK_UP, 0x0400_0000),
    (controls::RIGHT_STICK_DOWN, 0x0800_0000),
    (controls::STICK_RIGHT, 0x1000_0000),
    (controls::STICK_LEFT, 0x2000_0000),
    (controls::STICK_UP, 0x4000_0000),
    (controls::STICK_DOWN, 0x8000_0000),
    (controls::R3, 0),
    (controls::L3, 0),
];

/// The marks on the console, and the buttons they press.
pub const MARKS: [(GameButton, u32); 8] = [
    (GameButton::A, 0x001),
    (GameButton::B, 0x002),
    (GameButton::Select, 0x004),
    (GameButton::Start, 0x008),
    (GameButton::R, 0x100),
    (GameButton::L, 0x200),
    (GameButton::X, 0x400),
    (GameButton::Y, 0x800),
];

/// Frames for the game to draw, and for it to show a change of the controller.
const START_FRAMES: usize = 60;
const REACTION_FRAMES: usize = 6;

fn start() -> anyhow::Result<Machine> {
    let pads = vec![controls::controller(CORE)?];
    let mut machine = Machine::load(CORE, FILE_NAME, cxi(), pads)?;
    machine.run(START_FRAMES)?;
    Ok(machine)
}

/// What the game shows after `REACTION_FRAMES`.
fn react(machine: &mut Machine) -> anyhow::Result<Picture> {
    machine.run(REACTION_FRAMES)?;
    let (width, pixels) = machine.drawn()?.context("the core drew nothing")?;
    let screens = manifest_screens(CORE)?;
    let [upper, lower] = screens[..] else {
        anyhow::bail!("{} screens", screens.len());
    };
    let pixel =
        |screen: Rect, x: u32, y: u32| pixels[((screen.y + y) * width + screen.x + x) as usize];
    Picture::read(|x, y| pixel(upper, x, y), |x, y| pixel(lower, x, y))
}

#[test]
fn nintendo_3ds_controls() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut machine = start()?;
    for (control, buttons) in CONTROLS {
        for (held, buttons) in [(true, buttons), (false, 0)] {
            machine.player.pads[0].apply(control.event(held));
            let seen = react(&mut machine)?;
            // Whether it finds a save depends on the tests before: Azahar keeps the first save
            // directory that a process gives it, and the game host starts one for each game.
            ensure!(
                seen.buttons == buttons && seen.touched.is_none(),
                "{control:?}, held: {held}: {seen:x?}"
            );
        }
    }
    Ok(())
}

#[test]
fn the_nintendo_3ds_is_touched_where_the_player_points() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let split = Split::new(&manifest_screens(CORE)?)?.context("one screen")?;
    let mut machine = start()?;
    for (x, y) in [(0, 0), (319, 0), (0, 239), (319, 239), (170, 100)] {
        let at = |pixel: u32, size: u32| (f64::from(pixel) + 0.5) / f64::from(size);
        machine.player.pointer = Some(split.pointer((at(x, LOWER.0), at(y, LOWER.1))));
        let seen = react(&mut machine)?;
        ensure!(
            seen.touched.map(cell) == Some(cell((x, y))) && seen.buttons == 0,
            "touched at {x}, {y}: {seen:x?}"
        );
        machine.player.pointer = None;
        ensure!(react(&mut machine)?.touched.is_none(), "the touch is stuck");
    }
    Ok(())
}

#[test]
fn nintendo_3ds_speed_and_sound() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    controls::check_machine_speed_and_sound(&mut start()?, 59.83)
}

/// Whether a screen of `size` pixels, `colour` at each, is fitted in the part
/// of the output that starts at `left` and is `width` x `height`.
fn shows_screen(
    frame: &Frame,
    (left, width, height): (u32, u32, u32),
    size: (u32, u32),
    colour: impl Fn(u32, u32) -> Rgb,
) -> bool {
    let rect = layout::fit(width, height, size.0 as f32 / size.1 as f32);
    // The centre of every cell of 10 pixels, which no scaling mixes with
    // another colour.
    (5..size.1).step_by(10).all(|y| {
        (5..size.0).step_by(10).all(|x| {
            frame.pixel(
                left + rect.x + x * rect.width / size.0,
                rect.y + y * rect.height / size.1,
            ) == colour(x, y)
        })
    })
}

/// Waits until the game shows whether it is `saved`: both screens side by side
/// on the one output, or each on its own.
fn wait_for(session: &Session, game: &Game, saved: bool, two_outputs: bool) -> anyhow::Result<()> {
    let picture = Picture {
        saved,
        buttons: 0,
        touched: None,
    };
    let upper = |frame: &Frame, part| shows_screen(frame, part, UPPER, |x, y| picture.upper(x, y));
    let lower = |frame: &Frame, part| shows_screen(frame, part, LOWER, |x, y| picture.lower(x, y));
    let (width, height) = harness::OUTPUT_SIZE;
    let shown = if two_outputs {
        let external = (0, harness::EXTERNAL_SIZE.0, harness::EXTERNAL_SIZE.1);
        session
            .capture_until(|frame| upper(frame, (0, width, height)))
            .and_then(|_| {
                session.capture_output_until(harness::EXTERNAL, |frame| lower(frame, external))
            })
    } else {
        let half = width / 2;
        session.capture_until(|frame| {
            upper(frame, (0, half, height)) && lower(frame, (half, half, height))
        })
    };
    shown
        .map(drop)
        .with_context(|| format!("log:\n{}", game.log()))
}

/// Starts the game host on the file as the shell does, which knows nothing of the GPU.
fn start_game(session: &Session, content: &[u8]) -> anyhow::Result<Game> {
    start_game_with(session, content, "unknown")
}

fn start_game_with(session: &Session, content: &[u8], gpu_power: &str) -> anyhow::Result<Game> {
    let mut arguments = manifest_arguments(CORE)?;
    arguments.extend(["--gpu-power", gpu_power].map(str::to_owned));
    session.start_game(&Launch {
        core: &core_library(CORE)?,
        system: "3ds",
        file_name: FILE_NAME,
        content,
        options: &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        cache: None,
    })
}

#[test]
fn azahar_draws_at_the_scale_of_each_level() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let picture = (UPPER.0, UPPER.1 + LOWER.1);
    Machine::check_levels(CORE, FILE_NAME, &cxi(), picture)
}

#[test]
fn azahar_goes_down_a_level_in_play() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let picture = (UPPER.0, UPPER.1 + LOWER.1);
    Machine::check_levels_go_down(CORE, FILE_NAME, &cxi(), picture)
}

/// Exiting is how a game goes back to the console's menu.
#[test]
fn a_3ds_game_that_exits_ends() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = start_game(&session, &ending(EXIT))?;
    let status = game.wait_own_exit()?;
    ensure!(status.success(), "{status}; log:\n{}", game.log());
    Ok(())
}

/// The shell tells the player of a crash.
#[test]
fn a_3ds_game_that_crashes_or_cannot_start_is_a_crash() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    for (content, reason) in [
        (ending(BREAK), "The game crashed"),
        (hollow(), "The game cannot start"),
    ] {
        let mut game = start_game(&session, &content)?;
        let status = game.wait_own_exit()?;
        ensure!(
            status.signal() == Some(libc::SIGABRT) && game.log().contains(reason),
            "{status}; log:\n{}",
            game.log()
        );
    }
    Ok(())
}

#[test]
fn azahar_runs_a_3ds_game_on_one_and_two_outputs() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let saves = session.save_dir()?;
    let saved_file =
        || std::fs::read(saves.join("core").join(SAVE_FILE)).is_ok_and(|file| file == SIGNATURE);
    let content = cxi();

    let mut first = start_game(&session, &content)?;
    let client = first.connect()?;
    wait_for(&session, &first, false, false)?;
    wait_until(saved_file, "the save file")?;
    client.pause()?;
    ensure!(client.state()? == "paused");
    client.resume()?;
    wait_for(&session, &first, false, false)?;
    first.signal(Signal::TERM)?;
    ensure!(first.exit_code()? == 0, "log:\n{}", first.log());

    let mut second = start_game_with(&session, &content, GPU_POWER)?;
    second.connect()?;
    for (game, scale) in [(&first, 1.0), (&second, 2.0)] {
        ensure!(
            game_loaded_field(game, "width")? == f64::from(UPPER.0) * scale,
            "log:\n{}",
            game.log()
        );
    }
    wait_for(&session, &second, true, false)?;
    session.connect_external()?;
    second.spread_over(harness::OUTPUT, harness::EXTERNAL)?;
    wait_for(&session, &second, true, true)?;
    second.signal(Signal::TERM)?;
    ensure!(second.exit_code()? == 0, "log:\n{}", second.log());

    for game in [&first, &second] {
        let warnings = environment_warnings(game);
        ensure!(warnings.is_empty(), "{}", warnings.join("\n"));
    }
    Ok(())
}
