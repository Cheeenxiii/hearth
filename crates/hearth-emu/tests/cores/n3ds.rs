//! The Nintendo 3DS test game, written here from ARM machine code, and its tests:
//! a decrypted executable image (`.cxi`), which the core runs as an installed title, with
//! save data of its own. No third-party game is stored or downloaded, and the
//! test controls every byte the core sees.
//!
//! Each screen shows two colours, one per half. The upper half of the upper
//! screen tells a first run from one that finds the signature in the title's
//! save data, its lower half shows a stripe for each button held, and the lower
//! screen shows the touched cell in white.

use anyhow::{Context as _, ensure};
use rustix::process::Signal;

use crate::controls::{self, Control};
use crate::games::{Rgb, SIGNATURE};
use crate::machine::Machine;
use crate::support::harness::{self, Frame, Game, Launch, Session, wait_until};
use crate::video::layout::{self, Rect};
use crate::video::split::Split;
use crate::{SERIAL, core_library, environment_warnings, manifest_arguments, manifest_screens};

const CORE: &str = "azahar";

/// Name of the game file; its extension tells the core the format.
const FILE_NAME: &str = "game.cxi";

/// Width and height of the upper screen in pixels.
const UPPER: (u32, u32) = (400, 240);

/// Width and height of the lower screen in pixels.
const LOWER: (u32, u32) = (320, 240);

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

/// The program keeps the signature in its save data, then paints both screens
/// into video memory for ever. In r4 and r6 it holds sessions, in r7 the
/// colour that tells whether it found the signature, in r8 the state of the
/// buttons and the touch screen, and in r11 its thread's command buffer.
#[rustfmt::skip]
const PROGRAM: [u32; 286] = [
    0xEE1D_BF70, // 000 start: mrc p15, 0, r11, c13, c0, 3
    0xE28B_B080, // 004 add r11, r11, #0x80                    ; the command buffer of this thread
    0xE28F_1FD9, // 008 adr r1, port
    0xEF00_002D, // 00c svc 0x2d                               ; ConnectToPort
    0xE1A0_6001, // 010 mov r6, r1                             ; srv:
    0xE59F_0324, // 014 ldr r0, =0x00010002                    ; RegisterClient(process id)
    0xE3A0_1020, // 018 mov r1, #0x20
    0xE58B_1004, // 01c str r1, [r11, #4]
    0xE1A0_1006, // 020 mov r1, r6
    0xEB00_00C0, // 024 bl send
    0xE28F_5FD3, // 028 adr r5, fs                             ; the save data first: the game keeps its signature there
    0xEB00_0099, // 02c bl service
    0xE1A0_4000, // 030 mov r4, r0                             ; fs:USER
    0xE59F_0308, // 034 ldr r0, =0x08010002                    ; Initialize(process id)
    0xE3A0_1020, // 038 mov r1, #0x20
    0xE58B_1004, // 03c str r1, [r11, #4]
    0xE1A0_1004, // 040 mov r1, r4
    0xEB00_00B8, // 044 bl send
    0xEB00_009C, // 048 bl archive
    0xE350_0000, // 04c cmp r0, #0
    0x0A00_0003, // 050 beq opened
    0xE28F_0FD9, // 054 adr r0, format                         ; no save data yet: FormatThisUserSaveData
    0xE1A0_1004, // 058 mov r1, r4
    0xEB00_00A5, // 05c bl call
    0xEB00_0096, // 060 bl archive
    0xE28B_1008, // 064 opened: add r1, r11, #8
    0xE891_000C, // 068 ldmia r1, {r2, r3}                     ; the archive
    0xE28F_0FDA, // 06c adr r0, open
    0xE890_0003, // 070 ldmia r0, {r0, r1}
    0xE58B_1004, // 074 str r1, [r11, #4]
    0xE28B_5008, // 078 add r5, r11, #8
    0xE885_000C, // 07c stmia r5, {r2, r3}
    0xE28F_1FD7, // 080 adr r1, open_rest
    0xE891_002E, // 084 ldmia r1, {r1, r2, r3, r5}
    0xE28B_9010, // 088 add r9, r11, #16
    0xE8A9_002E, // 08c stmia r9!, {r1, r2, r3, r5}
    0xE59F_12B0, // 090 ldr r1, =(6 << 14 | 2)
    0xE28F_2FF5, // 094 adr r2, name
    0xE889_0006, // 098 stmia r9, {r1, r2}
    0xE1A0_1004, // 09c mov r1, r4
    0xEB00_00A1, // 0a0 bl send                                ; OpenFile("/save", read, write, create)
    0xE59B_500C, // 0a4 ldr r5, [r11, #12]
    0xE24D_D008, // 0a8 sub sp, sp, #8
    0xE3A0_0000, // 0ac mov r0, #0
    0xE58D_0000, // 0b0 str r0, [sp]
    0xE28F_0FCE, // 0b4 adr r0, read
    0xEB00_0087, // 0b8 bl file                                ; Read(0, 4 bytes)
    0xE59D_0000, // 0bc ldr r0, [sp]
    0xE59F_13A0, // 0c0 ldr r1, signature
    0xE150_0001, // 0c4 cmp r0, r1
    0x059F_727C, // 0c8 ldreq r7, =0x00ff00ff                  ; saved: green
    0x0A00_0003, // 0cc beq close
    0xE58D_1000, // 0d0 str r1, [sp]
    0xE28F_0FCB, // 0d4 adr r0, write
    0xEB00_007F, // 0d8 bl file                                ; Write(0, 4 bytes, flushed)
    0xE59F_726C, // 0dc ldr r7, =0xff0000ff                    ; first run: red
    0xE59F_026C, // 0e0 close: ldr r0, =0x08080000             ; Close
    0xE1A0_1005, // 0e4 mov r1, r5
    0xEB00_008F, // 0e8 bl send
    0xE28F_5FA5, // 0ec adr r5, hid
    0xEB00_0068, // 0f0 bl service
    0xE1A0_1000, // 0f4 mov r1, r0
    0xE3A0_080A, // 0f8 ldr r0, =0x000a0000                    ; GetIPCHandles
    0xEB00_008A, // 0fc bl send
    0xE59B_000C, // 100 ldr r0, [r11, #12]
    0xE3A0_1201, // 104 mov r1, #0x10000000
    0xE1A0_8001, // 108 mov r8, r1
    0xE3A0_2001, // 10c mov r2, #1
    0xE3A0_3201, // 110 mov r3, #0x10000000
    0xEF00_001F, // 114 svc 0x1f                               ; MapMemoryBlock: the state of the buttons and the touch screen
    0xE28F_5F9D, // 118 adr r5, irrst
    0xEB00_005D, // 11c bl service
    0xE1A0_4000, // 120 mov r4, r0
    0xE59F_022C, // 124 ldr r0, =0x00020080                    ; Initialize(8 ms, the stick as directions)
    0xE3A0_1008, // 128 mov r1, #8
    0xE58B_1004, // 12c str r1, [r11, #4]
    0xE3A0_1000, // 130 mov r1, #0
    0xE58B_1008, // 134 str r1, [r11, #8]
    0xE1A0_1004, // 138 mov r1, r4
    0xEB00_007A, // 13c bl send
    0xE1A0_1004, // 140 mov r1, r4
    0xE3A0_0801, // 144 mov r0, #0x00010000                    ; GetIPCHandles
    0xEB00_0077, // 148 bl send
    0xE59B_000C, // 14c ldr r0, [r11, #12]
    0xE288_1A01, // 150 add r1, r8, #0x1000
    0xE3A0_2001, // 154 mov r2, #1
    0xE3A0_3201, // 158 mov r3, #0x10000000
    0xEF00_001F, // 15c svc 0x1f                               ; MapMemoryBlock: the state of ZL, ZR and the C-stick
    0xE28F_5F8E, // 160 adr r5, gsp
    0xEB00_004B, // 164 bl service
    0xE1A0_4000, // 168 mov r4, r0
    0xE59F_01E8, // 16c ldr r0, =0x00160042                    ; AcquireRight(this process)
    0xE3A0_1000, // 170 mov r1, #0
    0xE58B_1004, // 174 str r1, [r11, #4]
    0xE58B_1008, // 178 str r1, [r11, #8]
    0xE59F_11DC, // 17c ldr r1, =0xffff8001
    0xE58B_100C, // 180 str r1, [r11, #12]
    0xE1A0_1004, // 184 mov r1, r4
    0xEB00_0067, // 188 bl send
    0xEB00_000F, // 18c bl paint
    0xE28F_0FA2, // 190 adr r0, upper                          ; SetBufferSwap, for each screen
    0xE1A0_1004, // 194 mov r1, r4
    0xEB00_0056, // 198 bl call
    0xE28F_0E2A, // 19c adr r0, lower
    0xE1A0_1004, // 1a0 mov r1, r4
    0xEB00_0053, // 1a4 bl call
    0xE59F_01B4, // 1a8 ldr r0, =0x000b0040                    ; SetLcdForceBlack(false)
    0xE3A0_1000, // 1ac mov r1, #0
    0xE58B_1004, // 1b0 str r1, [r11, #4]
    0xE1A0_1004, // 1b4 mov r1, r4
    0xEB00_005B, // 1b8 bl send
    0xE59F_01A4, // 1bc loop: ldr r0, =8000000
    0xE3A0_1000, // 1c0 mov r1, #0
    0xEF00_000A, // 1c4 svc 0x0a                               ; SleepThread(8 ms)
    0xEB00_0000, // 1c8 bl paint
    0xEAFF_FFFA, // 1cc b loop
    // Draws both screens. Rows of memory are columns of the screen, bottom pixel first.
    0xE92D_4030, // 1d0 paint: push {r4, r5, lr}
    0xE3A0_041F, // 1d4 mov r0, #0x1f000000                    ; the upper screen, in video memory
    0xE598_401C, // 1d8 ldr r4, [r8, #0x1c]                    ; the buttons
    0xE288_5A01, // 1dc add r5, r8, #0x1000
    0xE595_1010, // 1e0 ldr r1, [r5, #0x10]
    0xE085_1201, // 1e4 add r1, r5, r1, lsl #4
    0xE591_1018, // 1e8 ldr r1, [r1, #0x18]
    0xE184_4001, // 1ec orr r4, r4, r1                         ; with ZL, ZR and the C-stick
    0xE3A0_3000, // 1f0 mov r3, #0
    0xE1A0_21A3, // 1f4 upper_column: lsr r2, r3, #3           ; one button for each 8 columns
    0xE1A0_2234, // 1f8 lsr r2, r4, r2
    0xE312_0001, // 1fc tst r2, #1
    0x059F_2164, // 200 ldreq r2, =0x0000ffff                  ; released: blue
    0x13E0_24FF, // 204 ldrne r2, =0x00ffffff                  ; held: cyan
    0xE3A0_10F0, // 208 mov r1, #240
    0xE351_0078, // 20c upper_pixel: cmp r1, #120
    0xC480_2004, // 210 strgt r2, [r0], #4
    0xD480_7004, // 214 strle r7, [r0], #4
    0xE251_1001, // 218 subs r1, r1, #1
    0x1AFF_FFFA, // 21c bne upper_pixel
    0xE283_3001, // 220 add r3, r3, #1
    0xE353_0E19, // 224 cmp r3, #400
    0x1AFF_FFF1, // 228 bne upper_column
    0xE598_10B8, // 22c ldr r1, [r8, #0xb8]                    ; the latest touch
    0xE088_1181, // 230 add r1, r8, r1, lsl #3
    0xE281_10C8, // 234 add r1, r1, #0xc8
    0xE1D1_40B0, // 238 ldrh r4, [r1]
    0xE1D1_50B2, // 23c ldrh r5, [r1, #2]
    0xE591_1004, // 240 ldr r1, [r1, #4]
    0xE1A0_42A4, // 244 lsr r4, r4, #5                         ; its cell
    0xE1A0_52A5, // 248 lsr r5, r5, #5
    0xE311_0001, // 24c tst r1, #1
    0x03E0_4000, // 250 mvneq r4, #0                           ; none
    0xE3A0_041F, // 254 mov r0, #0x1f000000
    0xE280_0601, // 258 add r0, r0, #0x100000                  ; the lower screen
    0xE3A0_3000, // 25c mov r3, #0
    0xE3A0_10EF, // 260 lower_column: mov r1, #239
    0xE351_0078, // 264 lower_pixel: cmp r1, #120
    0xB3E0_2CFF, // 268 ldrlt r2, =0xffff00ff                  ; yellow
    0xA3E0_28FF, // 26c ldrge r2, =0xff00ffff                  ; magenta
    0xE154_02A3, // 270 cmp r4, r3, lsr #5
    0x0155_02A1, // 274 cmpeq r5, r1, lsr #5
    0x03E0_2000, // 278 mvneq r2, #0                           ; white
    0xE480_2004, // 27c str r2, [r0], #4
    0xE251_1001, // 280 subs r1, r1, #1
    0x5AFF_FFF6, // 284 bpl lower_pixel
    0xE283_3001, // 288 add r3, r3, #1
    0xE353_0D05, // 28c cmp r3, #320
    0x1AFF_FFF2, // 290 bne lower_column
    0xE8BD_8030, // 294 pop {r4, r5, pc}
    // GetServiceHandle of the name at r5: the handle in r0.
    0xE52D_E004, // 298 service: push {lr}
    0xE895_000E, // 29c ldmia r5, {r1, r2, r3}
    0xE3A0_5000, // 2a0 mov r5, #0
    0xE28B_0004, // 2a4 add r0, r11, #4
    0xE880_002E, // 2a8 stmia r0, {r1, r2, r3, r5}
    0xE59F_00BC, // 2ac ldr r0, =0x00050100
    0xE1A0_1006, // 2b0 mov r1, r6
    0xEB00_001C, // 2b4 bl send
    0xE59B_000C, // 2b8 ldr r0, [r11, #12]
    0xE49D_F004, // 2bc pop {pc}
    // OpenArchive(SaveData, empty path) on fs:USER.
    0xE52D_E004, // 2c0 archive: push {lr}
    0xE28F_00E0, // 2c4 adr r0, save_data
    0xE28F_1F67, // 2c8 adr r1, empty
    0xE58B_1014, // 2cc str r1, [r11, #20]
    0xE1A0_1004, // 2d0 mov r1, r4
    0xEB00_0007, // 2d4 bl call
    0xE49D_F004, // 2d8 pop {pc}
    // Reads or writes the four bytes on the stack with the request at r0, on the file r5.
    0xE52D_E004, // 2dc file: push {lr}
    0xE28D_1004, // 2e0 add r1, sp, #4
    0xE58B_1014, // 2e4 str r1, [r11, #20]                     ; the buffer of Read, then of Write
    0xE58B_1018, // 2e8 str r1, [r11, #24]
    0xE1A0_1005, // 2ec mov r1, r5
    0xEB00_0000, // 2f0 bl call
    0xE49D_F004, // 2f4 pop {pc}
    // Sends the request at r0, whose first word is its header, to the session r1.
    0xE92D_4010, // 2f8 call: push {r4, lr}
    0xE490_2004, // 2fc ldr r2, [r0], #4
    0xE1A0_3322, // 300 lsr r3, r2, #6
    0xE203_303F, // 304 and r3, r3, #0x3f                      ; its normal parameters
    0xE312_003F, // 308 tst r2, #0x3f
    0x1283_3001, // 30c addne r3, r3, #1                       ; and the descriptor of its buffer
    0xE28B_4004, // 310 add r4, r11, #4
    0xE490_C004, // 314 copy: ldr r12, [r0], #4
    0xE484_C004, // 318 str r12, [r4], #4
    0xE253_3001, // 31c subs r3, r3, #1
    0x1AFF_FFFB, // 320 bne copy
    0xE1A0_0002, // 324 mov r0, r2
    0xE8BD_4010, // 328 pop {r4, lr}
    // Sends the command buffer with the header r0 to the session r1: the result in r0.
    0xE58B_0000, // 32c send: str r0, [r11]
    0xE1A0_0001, // 330 mov r0, r1
    0xEF00_0032, // 334 svc 0x32                               ; SendSyncRequest
    0xE59B_0004, // 338 ldr r0, [r11, #4]
    0xE12F_FF1E, // 33c bx lr
    0x0001_0002, // 340 .pool
    0x0801_0002, // 344
    0x0001_8002, // 348
    0x00FF_00FF, // 34c
    0xFF00_00FF, // 350
    0x0808_0000, // 354
    0x0002_0080, // 358
    0x0016_0042, // 35c
    0xFFFF_8001, // 360
    0x000B_0040, // 364
    0x007A_1200, // 368
    0x0000_FFFF, // 36c
    0x0005_0100, // 370
    0x3A76_7273, // 374 port: .asciz "srv:"
    0x0000_0000, // 378
    0x553A_7366, // 37c fs: .ascii "fs:USER\0"
    0x0052_4553, // 380
    0x0000_0007, // 384 .word 7
    0x3A64_6968, // 388 hid: .ascii "hid:USER"
    0x5245_5355, // 38c
    0x0000_0008, // 390 .word 8
    0x723A_7269, // 394 irrst: .ascii "ir:rst\0\0"
    0x0000_7473, // 398
    0x0000_0006, // 39c .word 6
    0x3A70_7367, // 3a0 gsp: .ascii "gsp::Gpu"
    0x7570_473A, // 3a4
    0x0000_0008, // 3a8 .word 8
    0x080C_00C2, // 3ac save_data: .word 0x080c00c2, 4, 1, 1, 1 << 14 | 2
    0x0000_0004, // 3b0
    0x0000_0001, // 3b4
    0x0000_0001, // 3b8
    0x0000_4002, // 3bc
    0x080F_0180, // 3c0 format: .word 0x080f0180, 16, 1, 1, 1, 1, 0
    0x0000_0010, // 3c4
    0x0000_0001, // 3c8
    0x0000_0001, // 3cc
    0x0000_0001, // 3d0
    0x0000_0001, // 3d4
    0x0000_0000, // 3d8
    0x0802_01C2, // 3dc open: .word 0x080201c2, 0
    0x0000_0000, // 3e0
    0x0000_0003, // 3e4 open_rest: .word 3, 6, 7, 0
    0x0000_0006, // 3e8
    0x0000_0007, // 3ec
    0x0000_0000, // 3f0
    0x0802_00C2, // 3f4 read: .word 0x080200c2, 0, 0, 4, 4 << 4 | 0xc
    0x0000_0000, // 3f8
    0x0000_0000, // 3fc
    0x0000_0004, // 400
    0x0000_004C, // 404
    0x0803_0102, // 408 write: .word 0x08030102, 0, 0, 4, 1, 4 << 4 | 0xa
    0x0000_0000, // 40c
    0x0000_0000, // 410
    0x0000_0004, // 414
    0x0000_0001, // 418
    0x0000_004A, // 41c
    0x0005_0200, // 420 upper: .word 0x00050200, 0, 0, 0x1f000000, 0x1f000000, 960, 0x40, 0, 0
    0x0000_0000, // 424
    0x0000_0000, // 428
    0x1F00_0000, // 42c
    0x1F00_0000, // 430
    0x0000_03C0, // 434
    0x0000_0040, // 438
    0x0000_0000, // 43c
    0x0000_0000, // 440
    0x0005_0200, // 444 lower: .word 0x00050200, 1, 0, 0x1f100000, 0x1f100000, 960, 0, 0, 0
    0x0000_0001, // 448
    0x0000_0000, // 44c
    0x1F10_0000, // 450
    0x1F10_0000, // 454
    0x0000_03C0, // 458
    0x0000_0000, // 45c
    0x0000_0000, // 460
    0x0000_0000, // 464
    0x4854_5248, // 468 signature: .ascii "HRTH"
    0x0000_0000, // 46c empty: .word 0
    0x7661_732F, // 470 name: .asciz "/save"
    0x0000_0065, // 474
];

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
    for (index, service) in [b"fs:USER\0", b"hid:USER", b"ir:rst\0\0", b"gsp::Gpu"]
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
const CONTROLS: [(Control, u32); 24] = [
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
    let expected = |buttons| Picture {
        saved: false,
        buttons,
        touched: None,
    };
    for (control, buttons) in CONTROLS {
        for (held, buttons) in [(true, buttons), (false, 0)] {
            machine.player.pads[0].apply(control.event(held));
            let seen = react(&mut machine)?;
            ensure!(
                seen == expected(buttons),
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

#[test]
fn azahar_runs_a_3ds_game_on_one_and_two_outputs() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let library = core_library(CORE)?;
    let arguments = manifest_arguments(CORE)?;
    let session = Session::start()?;
    let saves = session.save_dir()?;
    let saved_file =
        || std::fs::read(saves.join("core").join(SAVE_FILE)).is_ok_and(|file| file == SIGNATURE);
    let launch = Launch {
        core: &library,
        system: "3ds",
        file_name: FILE_NAME,
        content: &cxi(),
        options: &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        cache: None,
    };

    let mut first = session.start_game(&launch)?;
    let client = first.connect()?;
    wait_for(&session, &first, false, false)?;
    wait_until(saved_file, "the save file")?;
    client.pause()?;
    ensure!(client.state()? == "paused");
    client.resume()?;
    wait_for(&session, &first, false, false)?;
    first.signal(Signal::TERM)?;
    ensure!(first.exit_code()? == 0, "log:\n{}", first.log());

    let mut second = session.start_game(&launch)?;
    second.connect()?;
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
