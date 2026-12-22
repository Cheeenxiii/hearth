//! The Nintendo 3DS test game, written here from ARM machine code: a decrypted
//! executable image (`.cxi`), which the core runs as an installed title, with
//! save data of its own. No third-party game is stored or downloaded, and the
//! test controls every byte the core sees.
//!
//! Each screen shows two colours, one per half. The upper half of the upper
//! screen tells a first run from one that finds the signature in the title's
//! save data, its lower half shows whether A is held, and the lower screen
//! shows the touched cell in white.

use crate::games::{Rgb, SIGNATURE};

/// Name of the game file; its extension tells the core the format.
pub const FILE_NAME: &str = "game.cxi";

/// Width and height of the upper screen in pixels.
pub const UPPER: (u32, u32) = (400, 240);

/// Width and height of the lower screen in pixels.
pub const LOWER: (u32, u32) = (320, 240);

/// Width and height of a cell of the lower screen in pixels.
pub const CELL: u32 = 32;

/// The save file in the save directory the host gives the core. It holds the
/// signature alone.
pub const SAVE_FILE: &str = "Azahar/sdmc/Nintendo 3DS/00000000000000000000000000000000/\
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
pub struct Picture {
    /// Whether the game found the signature in its save data when it started.
    pub saved: bool,
    /// Whether A is held.
    pub pressed: bool,
    /// The point of the lower screen that is touched, in its pixels.
    pub touched: Option<(u32, u32)>,
}

impl Picture {
    /// The colour of a pixel of the upper screen.
    pub fn upper(&self, _x: u32, y: u32) -> Rgb {
        match (y < UPPER.1 / 2, self.saved, self.pressed) {
            (true, false, _) => RED,
            (true, true, _) => GREEN,
            (false, _, false) => BLUE,
            (false, _, true) => CYAN,
        }
    }

    /// The colour of a pixel of the lower screen.
    pub fn lower(&self, x: u32, y: u32) -> Rgb {
        let cell = |(x, y): (u32, u32)| (x / CELL, y / CELL);
        if self.touched.map(cell) == Some(cell((x, y))) {
            WHITE
        } else if y < LOWER.1 / 2 {
            YELLOW
        } else {
            MAGENTA
        }
    }
}

/// Whether the content of [`SAVE_FILE`] is what the game writes.
pub fn is_saved(file: &[u8]) -> bool {
    file == SIGNATURE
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
const PROGRAM: [u32; 256] = [
    0xEE1D_BF70, // 000 start: mrc p15, 0, r11, c13, c0, 3
    0xE28B_B080, // 004 add r11, r11, #0x80                    ; the command buffer of this thread
    0xE28F_1FBE, // 008 adr r1, port
    0xEF00_002D, // 00c svc 0x2d                               ; ConnectToPort
    0xE1A0_6001, // 010 mov r6, r1                             ; srv:
    0xE59F_02BC, // 014 ldr r0, =0x00010002                    ; RegisterClient(process id)
    0xE3A0_1020, // 018 mov r1, #0x20
    0xE58B_1004, // 01c str r1, [r11, #4]
    0xE1A0_1006, // 020 mov r1, r6
    0xEB00_00A6, // 024 bl send
    0xE28F_5E2E, // 028 adr r5, fs                             ; the save data first: the game keeps its signature there
    0xEB00_007F, // 02c bl service
    0xE1A0_4000, // 030 mov r4, r0                             ; fs:USER
    0xE59F_02A0, // 034 ldr r0, =0x08010002                    ; Initialize(process id)
    0xE3A0_1020, // 038 mov r1, #0x20
    0xE58B_1004, // 03c str r1, [r11, #4]
    0xE1A0_1004, // 040 mov r1, r4
    0xEB00_009E, // 044 bl send
    0xEB00_0082, // 048 bl archive
    0xE350_0000, // 04c cmp r0, #0
    0x0A00_0003, // 050 beq opened
    0xE28F_0FBB, // 054 adr r0, format                         ; no save data yet: FormatThisUserSaveData
    0xE1A0_1004, // 058 mov r1, r4
    0xEB00_008B, // 05c bl call
    0xEB00_007C, // 060 bl archive
    0xE28B_1008, // 064 opened: add r1, r11, #8
    0xE891_000C, // 068 ldmia r1, {r2, r3}                     ; the archive
    0xE28F_0E2F, // 06c adr r0, open
    0xE890_0003, // 070 ldmia r0, {r0, r1}
    0xE58B_1004, // 074 str r1, [r11, #4]
    0xE28B_5008, // 078 add r5, r11, #8
    0xE885_000C, // 07c stmia r5, {r2, r3}
    0xE28F_1FB9, // 080 adr r1, open_rest
    0xE891_002E, // 084 ldmia r1, {r1, r2, r3, r5}
    0xE28B_9010, // 088 add r9, r11, #16
    0xE8A9_002E, // 08c stmia r9!, {r1, r2, r3, r5}
    0xE59F_1248, // 090 ldr r1, =(6 << 14 | 2)
    0xE28F_2FD7, // 094 adr r2, name
    0xE889_0006, // 098 stmia r9, {r1, r2}
    0xE1A0_1004, // 09c mov r1, r4
    0xEB00_0087, // 0a0 bl send                                ; OpenFile("/save", read, write, create)
    0xE59B_500C, // 0a4 ldr r5, [r11, #12]
    0xE24D_D008, // 0a8 sub sp, sp, #8
    0xE3A0_0000, // 0ac mov r0, #0
    0xE58D_0000, // 0b0 str r0, [sp]
    0xE28F_0D0B, // 0b4 adr r0, read
    0xEB00_006D, // 0b8 bl file                                ; Read(0, 4 bytes)
    0xE59D_0000, // 0bc ldr r0, [sp]
    0xE59F_1328, // 0c0 ldr r1, signature
    0xE150_0001, // 0c4 cmp r0, r1
    0x059F_7214, // 0c8 ldreq r7, =0x00ff00ff                  ; saved: green
    0x0A00_0003, // 0cc beq close
    0xE58D_1000, // 0d0 str r1, [sp]
    0xE28F_0FAD, // 0d4 adr r0, write
    0xEB00_0065, // 0d8 bl file                                ; Write(0, 4 bytes, flushed)
    0xE59F_7204, // 0dc ldr r7, =0xff0000ff                    ; first run: red
    0xE59F_0204, // 0e0 close: ldr r0, =0x08080000             ; Close
    0xE1A0_1005, // 0e4 mov r1, r5
    0xEB00_0075, // 0e8 bl send
    0xE28F_5F8A, // 0ec adr r5, hid
    0xEB00_004E, // 0f0 bl service
    0xE1A0_1000, // 0f4 mov r1, r0
    0xE3A0_080A, // 0f8 ldr r0, =0x000a0000                    ; GetIPCHandles
    0xEB00_0070, // 0fc bl send
    0xE59B_000C, // 100 ldr r0, [r11, #12]
    0xE3A0_1201, // 104 mov r1, #0x10000000
    0xE1A0_8001, // 108 mov r8, r1
    0xE3A0_2001, // 10c mov r2, #1
    0xE3A0_3201, // 110 mov r3, #0x10000000
    0xEF00_001F, // 114 svc 0x1f                               ; MapMemoryBlock: the state of the buttons and the touch screen
    0xE28F_5F82, // 118 adr r5, gsp
    0xEB00_0043, // 11c bl service
    0xE1A0_4000, // 120 mov r4, r0
    0xE59F_01C4, // 124 ldr r0, =0x00160042                    ; AcquireRight(this process)
    0xE3A0_1000, // 128 mov r1, #0
    0xE58B_1004, // 12c str r1, [r11, #4]
    0xE58B_1008, // 130 str r1, [r11, #8]
    0xE59F_11B8, // 134 ldr r1, =0xffff8001
    0xE58B_100C, // 138 str r1, [r11, #12]
    0xE1A0_1004, // 13c mov r1, r4
    0xEB00_005F, // 140 bl send
    0xEB00_000F, // 144 bl paint
    0xE28F_0F96, // 148 adr r0, upper                          ; SetBufferSwap, for each screen
    0xE1A0_1004, // 14c mov r1, r4
    0xEB00_004E, // 150 bl call
    0xE28F_0E27, // 154 adr r0, lower
    0xE1A0_1004, // 158 mov r1, r4
    0xEB00_004B, // 15c bl call
    0xE59F_0190, // 160 ldr r0, =0x000b0040                    ; SetLcdForceBlack(false)
    0xE3A0_1000, // 164 mov r1, #0
    0xE58B_1004, // 168 str r1, [r11, #4]
    0xE1A0_1004, // 16c mov r1, r4
    0xEB00_0053, // 170 bl send
    0xE59F_0180, // 174 loop: ldr r0, =8000000
    0xE3A0_1000, // 178 mov r1, #0
    0xEF00_000A, // 17c svc 0x0a                               ; SleepThread(8 ms)
    0xEB00_0000, // 180 bl paint
    0xEAFF_FFFA, // 184 b loop
    // Draws both screens. Rows of memory are columns of the screen, bottom pixel first.
    0xE92D_4030, // 188 paint: push {r4, r5, lr}
    0xE3A0_041F, // 18c mov r0, #0x1f000000                    ; the upper screen, in video memory
    0xE598_101C, // 190 ldr r1, [r8, #0x1c]
    0xE311_0001, // 194 tst r1, #1                             ; A held?
    0x059F_2160, // 198 ldreq r2, =0x0000ffff                  ; blue
    0x13E0_24FF, // 19c ldrne r2, =0x00ffffff                  ; cyan
    0xE3A0_3E19, // 1a0 mov r3, #400
    0xE3A0_10F0, // 1a4 upper_column: mov r1, #240
    0xE351_0078, // 1a8 upper_pixel: cmp r1, #120
    0xC480_2004, // 1ac strgt r2, [r0], #4
    0xD480_7004, // 1b0 strle r7, [r0], #4
    0xE251_1001, // 1b4 subs r1, r1, #1
    0x1AFF_FFFA, // 1b8 bne upper_pixel
    0xE253_3001, // 1bc subs r3, r3, #1
    0x1AFF_FFF7, // 1c0 bne upper_column
    0xE598_10B8, // 1c4 ldr r1, [r8, #0xb8]                    ; the latest touch
    0xE088_1181, // 1c8 add r1, r8, r1, lsl #3
    0xE281_10C8, // 1cc add r1, r1, #0xc8
    0xE1D1_40B0, // 1d0 ldrh r4, [r1]
    0xE1D1_50B2, // 1d4 ldrh r5, [r1, #2]
    0xE591_1004, // 1d8 ldr r1, [r1, #4]
    0xE1A0_42A4, // 1dc lsr r4, r4, #5                         ; its cell
    0xE1A0_52A5, // 1e0 lsr r5, r5, #5
    0xE311_0001, // 1e4 tst r1, #1
    0x03E0_4000, // 1e8 mvneq r4, #0                           ; none
    0xE3A0_041F, // 1ec mov r0, #0x1f000000
    0xE280_0601, // 1f0 add r0, r0, #0x100000                  ; the lower screen
    0xE3A0_3000, // 1f4 mov r3, #0
    0xE3A0_10EF, // 1f8 lower_column: mov r1, #239
    0xE351_0078, // 1fc lower_pixel: cmp r1, #120
    0xB3E0_2CFF, // 200 ldrlt r2, =0xffff00ff                  ; yellow
    0xA3E0_28FF, // 204 ldrge r2, =0xff00ffff                  ; magenta
    0xE154_02A3, // 208 cmp r4, r3, lsr #5
    0x0155_02A1, // 20c cmpeq r5, r1, lsr #5
    0x03E0_2000, // 210 mvneq r2, #0                           ; white
    0xE480_2004, // 214 str r2, [r0], #4
    0xE251_1001, // 218 subs r1, r1, #1
    0x5AFF_FFF6, // 21c bpl lower_pixel
    0xE283_3001, // 220 add r3, r3, #1
    0xE353_0D05, // 224 cmp r3, #320
    0x1AFF_FFF2, // 228 bne lower_column
    0xE8BD_8030, // 22c pop {r4, r5, pc}
    // GetServiceHandle of the name at r5: the handle in r0.
    0xE52D_E004, // 230 service: push {lr}
    0xE895_000E, // 234 ldmia r5, {r1, r2, r3}
    0xE3A0_5000, // 238 mov r5, #0
    0xE28B_0004, // 23c add r0, r11, #4
    0xE880_002E, // 240 stmia r0, {r1, r2, r3, r5}
    0xE59F_00B8, // 244 ldr r0, =0x00050100
    0xE1A0_1006, // 248 mov r1, r6
    0xEB00_001C, // 24c bl send
    0xE59B_000C, // 250 ldr r0, [r11, #12]
    0xE49D_F004, // 254 pop {pc}
    // OpenArchive(SaveData, empty path) on fs:USER.
    0xE52D_E004, // 258 archive: push {lr}
    0xE28F_00D0, // 25c adr r0, save_data
    0xE28F_1F63, // 260 adr r1, empty
    0xE58B_1014, // 264 str r1, [r11, #20]
    0xE1A0_1004, // 268 mov r1, r4
    0xEB00_0007, // 26c bl call
    0xE49D_F004, // 270 pop {pc}
    // Reads or writes the four bytes on the stack with the request at r0, on the file r5.
    0xE52D_E004, // 274 file: push {lr}
    0xE28D_1004, // 278 add r1, sp, #4
    0xE58B_1014, // 27c str r1, [r11, #20]                     ; the buffer of Read, then of Write
    0xE58B_1018, // 280 str r1, [r11, #24]
    0xE1A0_1005, // 284 mov r1, r5
    0xEB00_0000, // 288 bl call
    0xE49D_F004, // 28c pop {pc}
    // Sends the request at r0, whose first word is its header, to the session r1.
    0xE92D_4010, // 290 call: push {r4, lr}
    0xE490_2004, // 294 ldr r2, [r0], #4
    0xE1A0_3322, // 298 lsr r3, r2, #6
    0xE203_303F, // 29c and r3, r3, #0x3f                      ; its normal parameters
    0xE312_003F, // 2a0 tst r2, #0x3f
    0x1283_3001, // 2a4 addne r3, r3, #1                       ; and the descriptor of its buffer
    0xE28B_4004, // 2a8 add r4, r11, #4
    0xE490_C004, // 2ac copy: ldr r12, [r0], #4
    0xE484_C004, // 2b0 str r12, [r4], #4
    0xE253_3001, // 2b4 subs r3, r3, #1
    0x1AFF_FFFB, // 2b8 bne copy
    0xE1A0_0002, // 2bc mov r0, r2
    0xE8BD_4010, // 2c0 pop {r4, lr}
    // Sends the command buffer with the header r0 to the session r1: the result in r0.
    0xE58B_0000, // 2c4 send: str r0, [r11]
    0xE1A0_0001, // 2c8 mov r0, r1
    0xEF00_0032, // 2cc svc 0x32                               ; SendSyncRequest
    0xE59B_0004, // 2d0 ldr r0, [r11, #4]
    0xE12F_FF1E, // 2d4 bx lr
    0x0001_0002, // 2d8 .pool
    0x0801_0002, // 2dc
    0x0001_8002, // 2e0
    0x00FF_00FF, // 2e4
    0xFF00_00FF, // 2e8
    0x0808_0000, // 2ec
    0x0016_0042, // 2f0
    0xFFFF_8001, // 2f4
    0x000B_0040, // 2f8
    0x007A_1200, // 2fc
    0x0000_FFFF, // 300
    0x0005_0100, // 304
    0x3A76_7273, // 308 port: .asciz "srv:"
    0x0000_0000, // 30c
    0x553A_7366, // 310 fs: .ascii "fs:USER\0"
    0x0052_4553, // 314
    0x0000_0007, // 318 .word 7
    0x3A64_6968, // 31c hid: .ascii "hid:USER"
    0x5245_5355, // 320
    0x0000_0008, // 324 .word 8
    0x3A70_7367, // 328 gsp: .ascii "gsp::Gpu"
    0x7570_473A, // 32c
    0x0000_0008, // 330 .word 8
    0x080C_00C2, // 334 save_data: .word 0x080c00c2, 4, 1, 1, 1 << 14 | 2
    0x0000_0004, // 338
    0x0000_0001, // 33c
    0x0000_0001, // 340
    0x0000_4002, // 344
    0x080F_0180, // 348 format: .word 0x080f0180, 16, 1, 1, 1, 1, 0
    0x0000_0010, // 34c
    0x0000_0001, // 350
    0x0000_0001, // 354
    0x0000_0001, // 358
    0x0000_0001, // 35c
    0x0000_0000, // 360
    0x0802_01C2, // 364 open: .word 0x080201c2, 0
    0x0000_0000, // 368
    0x0000_0003, // 36c open_rest: .word 3, 6, 7, 0
    0x0000_0006, // 370
    0x0000_0007, // 374
    0x0000_0000, // 378
    0x0802_00C2, // 37c read: .word 0x080200c2, 0, 0, 4, 4 << 4 | 0xc
    0x0000_0000, // 380
    0x0000_0000, // 384
    0x0000_0004, // 388
    0x0000_004C, // 38c
    0x0803_0102, // 390 write: .word 0x08030102, 0, 0, 4, 1, 4 << 4 | 0xa
    0x0000_0000, // 394
    0x0000_0000, // 398
    0x0000_0004, // 39c
    0x0000_0001, // 3a0
    0x0000_004A, // 3a4
    0x0005_0200, // 3a8 upper: .word 0x00050200, 0, 0, 0x1f000000, 0x1f000000, 960, 0x40, 0, 0
    0x0000_0000, // 3ac
    0x0000_0000, // 3b0
    0x1F00_0000, // 3b4
    0x1F00_0000, // 3b8
    0x0000_03C0, // 3bc
    0x0000_0040, // 3c0
    0x0000_0000, // 3c4
    0x0000_0000, // 3c8
    0x0005_0200, // 3cc lower: .word 0x00050200, 1, 0, 0x1f100000, 0x1f100000, 960, 0, 0, 0
    0x0000_0001, // 3d0
    0x0000_0000, // 3d4
    0x1F10_0000, // 3d8
    0x1F10_0000, // 3dc
    0x0000_03C0, // 3e0
    0x0000_0000, // 3e4
    0x0000_0000, // 3e8
    0x0000_0000, // 3ec
    0x4854_5248, // 3f0 signature: .ascii "HRTH"
    0x0000_0000, // 3f4 empty: .word 0
    0x7661_732F, // 3f8 name: .asciz "/save"
    0x0000_0065, // 3fc
];

/// The executable image: a header, the extended header that describes the
/// program to the console's loader, and a file system that holds the program
/// alone. Its signatures and hashes stay empty: the core does not check them.
pub fn cxi() -> Vec<u8> {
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
    for (index, service) in [b"fs:USER\0", b"hid:USER", b"gsp::Gpu"].iter().enumerate() {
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
