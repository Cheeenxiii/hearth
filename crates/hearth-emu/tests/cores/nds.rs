//! The Nintendo DS: its test games, written here from machine code for the
//! console's two processors, and what the other cores have no test for: two
//! screens in one picture, the stylus, and files the core must refuse. No
//! third-party game is stored or downloaded, and the test controls every byte
//! the core sees.
//!
//! In the game of both screens, each shows two colours, one per half. The upper
//! half of the upper screen tells a first run from one that finds the signature
//! in the cartridge's save chip, and the lower screen shows the touched cell in
//! white.

use std::os::unix::process::ExitStatusExt as _;
use std::time::Duration;

use anyhow::{Context as _, ensure};
use evdev::InputEvent;

use crate::controls::{R2, controller, right_stick};
use crate::games::{Game, Rgb, SIGNATURE};
use crate::libretro::Memory;
use crate::machine::Machine;
use crate::support::harness::{self, Launch, Session};
use crate::touch::{Stylus, TouchScreen};
use crate::video::split::Split;
use crate::{
    MELONDS_DS, SERIAL, core_library, manifest_arguments, manifest_screens, manifest_values,
};

/// Name of the game file; its extension tells the core the system.
const FILE_NAME: &str = "game.nds";

/// Width and height of one screen in pixels.
const SCREEN: (u32, u32) = (256, 192);

/// Width and height of a cell of the lower screen in pixels.
const CELL: u32 = 32;

/// A colour component at its highest value, 31, as the core shows it.
const FULL: u8 = 0xFB;

const RED: Rgb = [FULL, 0, 0];
const GREEN: Rgb = [0, FULL, 0];
const BLUE: Rgb = [0, 0, FULL];
const YELLOW: Rgb = [FULL, FULL, 0];
const MAGENTA: Rgb = [FULL, 0, FULL];
const WHITE: Rgb = [FULL, FULL, FULL];

/// What the game of both screens shows.
#[derive(Clone, Copy, Debug)]
struct Picture {
    /// Whether the game found the signature in the save chip when it started.
    saved: bool,
    /// The point of the lower screen that is touched, in its pixels.
    touched: Option<(u32, u32)>,
}

impl Picture {
    /// The colour of a pixel of the upper screen.
    fn upper(&self, y: u32) -> Rgb {
        match (y < SCREEN.1 / 2, self.saved) {
            (true, false) => RED,
            (true, true) => GREEN,
            (false, _) => BLUE,
        }
    }

    /// The colour of a pixel of the lower screen.
    fn lower(&self, x: u32, y: u32) -> Rgb {
        let cell = |(x, y): (u32, u32)| (x / CELL, y / CELL);
        if self.touched.map(cell) == Some(cell((x, y))) {
            WHITE
        } else if y < SCREEN.1 / 2 {
            YELLOW
        } else {
            MAGENTA
        }
    }
}

/// Where the processors find their programs in memory, and the file offsets
/// they are loaded from.
const ARM9_MEMORY: u32 = 0x0200_0000;
const ARM9_FILE: usize = 0x4000;
const ARM7_MEMORY: u32 = 0x0238_0000;
const ARM7_FILE: usize = 0x8000;

/// The part of the ARM9's program that cartridges encrypt in their first
/// 2 KiB, and which the code therefore leaves out.
const SECURE_AREA: usize = 0x800;

/// The word that stands twice at the start of a decrypted secure area.
const DECRYPTED: u32 = 0xE7FF_DEFF;

/// Sends the r1 bytes at r0 to the save chip and puts its replies in their place.
#[rustfmt::skip]
const TRANSFER: [u32; 15] = [
    0xE288_2E1A, // transfer: add r2, r8, #0x1a0
    0xE251_1001, // byte: subs r1, r1, #1
    0xE3A0_3A0A, // mov r3, #0xa000
    0x1383_3040, // orrne r3, r3, #0x40
    0xE1C2_30B0, // strh r3, [r2]
    0xE5D0_3000, // ldrb r3, [r0]
    0xE1C2_30B2, // strh r3, [r2, #2]
    0xE1D2_30B0, // busy: ldrh r3, [r2]
    0xE313_0080, // tst r3, #0x80
    0x1AFF_FFFC, // bne busy
    0xE1D2_30B2, // ldrh r3, [r2, #2]
    0xE4C0_3001, // strb r3, [r0], #1
    0xE351_0000, // cmp r1, #0
    0x1AFF_FFF2, // bne byte
    0xE12F_FF1E, // bx lr
];

/// The ARM9 of the two screens' game keeps the signature in the save chip, paints both screens and
/// moves the white cell.
#[rustfmt::skip]
const SCREENS: [u32; 89] = [
    0xE3A0_8301, // 800 mov r8, #0x04000000
    0xE3A0_0A0E, // 804 mov r0, #0xe000
    0xE380_0080, // 808 orr r0, r0, #0x80
    0xE288_1C02, // 80c add r1, r8, #0x200
    0xE1C1_00B4, // 810 strh r0, [r1, #4]                ; EXMEMCNT: the ARM9 owns the cartridge bus
    0xE59F_01A4, // 814 ldr r0, reading
    0xE3A0_1007, // 818 mov r1, #7                       ; read the save chip: command 3, address 0, 4 bytes
    0xEB00_0050, // 81c bl transfer
    0xE59F_6198, // 820 ldr r6, reading
    0xE596_0003, // 824 ldr r0, [r6, #3]
    0xE596_100B, // 828 ldr r1, [r6, #11]
    0xE150_0001, // 82c cmp r0, r1                       ; the signature, against the one to write
    0x059F_7168, // 830 ldreq r7, green                  ; saved: colour B
    0x0A00_0006, // 834 beq paint
    0xE28F_0F62, // 838 adr r0, enable                   ; command 6: allow the next write
    0xE3A0_1001, // 83c mov r1, #1
    0xEB00_0047, // 840 bl transfer
    0xE59F_0178, // 844 ldr r0, writing                  ; command 2, address 0, the signature
    0xE3A0_1007, // 848 mov r1, #7
    0xEB00_0044, // 84c bl transfer
    0xE59F_714C, // 850 ldr r7, red                      ; first run: colour A
    0xE288_1C03, // 854 paint: add r1, r8, #0x300
    0xE59F_0154, // 858 ldr r0, power
    0xE1C1_00B4, // 85c strh r0, [r1, #4]                ; POWCNT1: both screens on, engine A above
    0xE288_1C02, // 860 add r1, r8, #0x200
    0xE3A0_0080, // 864 mov r0, #0x80
    0xE5C1_0040, // 868 strb r0, [r1, #0x40]             ; VRAMCNT_A: the processor writes bank A
    0xE3A0_0084, // 86c mov r0, #0x84
    0xE5C1_0042, // 870 strb r0, [r1, #0x42]             ; VRAMCNT_C: bank C is engine B's background
    0xE3A0_051A, // 874 mov r0, #0x06800000              ; bank A: the upper screen
    0xE1A0_1007, // 878 mov r1, r7
    0xEB00_0027, // 87c bl half
    0xE59F_1120, // 880 ldr r1, blue
    0xEB00_0025, // 884 bl half
    0xE3A0_0662, // 888 mov r0, #0x06200000              ; bank C: the lower screen
    0xE59F_1118, // 88c ldr r1, yellow
    0xEB00_0022, // 890 bl half
    0xE59F_1114, // 894 ldr r1, magenta
    0xEB00_0020, // 898 bl half
    0xE3A0_0802, // 89c mov r0, #0x20000
    0xE588_0000, // 8a0 str r0, [r8]                     ; DISPCNT_A: show bank A as it is
    0xE288_1A01, // 8a4 add r1, r8, #0x1000
    0xE59F_0108, // 8a8 ldr r0, control
    0xE1C1_00BE, // 8ac strh r0, [r1, #0xe]              ; BG3CNT_B: a 256x256 bitmap of 15-bit colours
    0xE3A0_2C01, // 8b0 mov r2, #0x100
    0xE3A0_4401, // 8b4 mov r4, #0x1000000
    0xE3A0_5000, // 8b8 mov r5, #0
    0xE3A0_6000, // 8bc mov r6, #0
    0xE281_0030, // 8c0 add r0, r1, #0x30
    0xE880_0074, // 8c4 stmia r0, {r2, r4, r5, r6}       ; BG3PA_B to BG3Y_B: neither scaled nor moved
    0xE59F_00EC, // 8c8 ldr r0, display
    0xE581_0000, // 8cc str r0, [r1]                     ; DISPCNT_B: mode 5, background 3 on
    0xE3A0_6621, // 8d0 mov r6, #0x02100000              ; where the ARM7 leaves the touched cell
    0xE1D8_00B4, // 8d4 frame: ldrh r0, [r8, #4]         ; DISPSTAT: wait for the end of a vertical blank
    0xE310_0001, // 8d8 tst r0, #1
    0x1AFF_FFFC, // 8dc bne frame
    0xE1D8_00B4, // 8e0 blank: ldrh r0, [r8, #4]         ; then for the start of the next one
    0xE310_0001, // 8e4 tst r0, #1
    0x0AFF_FFFC, // 8e8 beq blank
    0xE596_4000, // 8ec ldr r4, [r6]
    0xE154_0005, // 8f0 cmp r4, r5
    0x0AFF_FFF6, // 8f4 beq frame
    0xE1A0_0005, // 8f8 mov r0, r5                       ; the cell shown so far gets its background back
    0xE355_0903, // 8fc cmp r5, #0xc000
    0x359F_10A4, // 900 ldrlo r1, yellow
    0x259F_10A4, // 904 ldrhs r1, magenta
    0xEB00_0009, // 908 bl cell
    0xE1A0_0004, // 90c mov r0, r4                       ; the touched cell turns white
    0xE3E0_1000, // 910 mvn r1, #0
    0xEB00_0006, // 914 bl cell
    0xE1A0_5004, // 918 mov r5, r4
    0xEAFF_FFEC, // 91c b frame
    0xE3A0_2A03, // 920 half: mov r2, #0x3000
    0xE480_1004, // 924 fill: str r1, [r0], #4
    0xE252_2001, // 928 subs r2, r2, #1
    0x1AFF_FFFC, // 92c bne fill
    0xE12F_FF1E, // 930 bx lr
    0xE250_0001, // 934 cell: subs r0, r0, #1            ; 0 is no cell
    0x412F_FF1E, // 938 bxmi lr
    0xE280_0662, // 93c add r0, r0, #0x06200000
    0xE3A0_2020, // 940 mov r2, #32
    0xE3A0_3010, // 944 row: mov r3, #16
    0xE480_1004, // 948 pixel: str r1, [r0], #4
    0xE253_3001, // 94c subs r3, r3, #1
    0x1AFF_FFFC, // 950 bne pixel
    0xE280_0D07, // 954 add r0, r0, #448
    0xE252_2001, // 958 subs r2, r2, #1
    0x1AFF_FFF8, // 95c bne row
    0xE12F_FF1E, // 960 bx lr
];

/// What `SCREENS` reads, after `TRANSFER`.
#[rustfmt::skip]
const SCREENS_DATA: [u32; 14] = [
    0x83E0_83E0, // 9a0 green: .word 0x83e083e0
    0x801F_801F, // 9a4 red: .word 0x801f801f
    0xFC00_FC00, // 9a8 blue: .word 0xfc00fc00
    0x83FF_83FF, // 9ac yellow: .word 0x83ff83ff
    0xFC1F_FC1F, // 9b0 magenta: .word 0xfc1ffc1f
    0x0000_8203, // 9b4 power: .word 0x8203
    0x0000_4084, // 9b8 control: .word 0x4084
    0x0001_0805, // 9bc display: .word 0x10805
    0x0200_09C9, // 9c0 reading: .word read
    0x0200_09D1, // 9c4 writing: .word write
    0x0000_0306, // 9c8 enable: .byte 6; read: .byte 3, 0, 0
    0x0000_0000, // 9cc .byte 0, 0, 0, 0, 0
    0x0000_0200, // 9d0 write: .byte 2, 0, 0
    0x4854_5248, // 9d4 .ascii "HRTH"
];

/// Its ARM7, the only processor wired to the touch screen, leaves at
/// 0x02100000 the offset of the touched cell in the lower screen's bitmap,
/// plus 1, or 0.
#[rustfmt::skip]
const TOUCH_ARM7: [u32; 35] = [
    0xE3A0_8301, // 000 mov r8, #0x04000000
    0xE288_8C01, // 004 add r8, r8, #0x100
    0xE3A0_9621, // 008 mov r9, #0x02100000
    0xE1D8_03B6, // 00c frame: ldrh r0, [r8, #0x36]      ; EXTKEYIN: bit 6 is clear while the pen is down
    0xE210_0040, // 010 ands r0, r0, #0x40
    0x1A00_0009, // 014 bne store
    0xE3A0_00D4, // 018 mov r0, #0xd4                    ; touch chip: read X, 12 bits, of which the first byte has 7
    0xEB00_000A, // 01c bl axis
    0xE1A0_4000, // 020 mov r4, r0
    0xE3A0_0094, // 024 mov r0, #0x94                    ; touch chip: read Y, 12 bits, of which the first byte has 7
    0xEB00_0007, // 028 bl axis
    0xE1A0_0700, // 02c mov r0, r0, lsl #14              ; 32 lines of 512 bytes a row
    0xE080_0304, // 030 add r0, r0, r4, lsl #6           ; 32 pixels of 2 bytes a column
    0xE280_0001, // 034 add r0, r0, #1                   ; 0 is no cell
    0xE589_0000, // 038 str r0, [r9]
    0xEAFF_FFF2, // 03c b frame
    0xE3A0_0000, // 040 store: mov r0, #0
    0xE589_0000, // 044 str r0, [r9]
    0xEAFF_FFEF, // 048 b frame
    0xE3A0_1C8A, // 04c axis: mov r1, #0x8a00            ; SPICNT: touch chip, kept selected
    0xE1C8_1CB0, // 050 strh r1, [r8, #0xc0]
    0xE1C8_0CB2, // 054 strh r0, [r8, #0xc2]
    0xE1D8_1CB0, // 058 busy: ldrh r1, [r8, #0xc0]
    0xE311_0080, // 05c tst r1, #0x80
    0x1AFF_FFFC, // 060 bne busy
    0xE3A0_1C82, // 064 mov r1, #0x8200                  ; SPICNT: touch chip, last byte
    0xE1C8_1CB0, // 068 strh r1, [r8, #0xc0]
    0xE3A0_1000, // 06c mov r1, #0
    0xE1C8_1CB2, // 070 strh r1, [r8, #0xc2]
    0xE1D8_1CB0, // 074 reply: ldrh r1, [r8, #0xc0]
    0xE311_0080, // 078 tst r1, #0x80
    0x1AFF_FFFC, // 07c bne reply
    0xE1D8_0CB2, // 080 ldrh r0, [r8, #0xc2]
    0xE1A0_0220, // 084 mov r0, r0, lsr #4               ; a cell is 16 of the 128 steps
    0xE12F_FF1E, // 088 bx lr
];

/// The ARM7 of the plain game has nothing to do.
const IDLE_ARM7: [u32; 1] = [
    0xEAFF_FFFE, // spin: b spin
];

/// The ARM9 of the plain game: colour A and the signature on a first run, colour B
/// when it finds the signature.
#[rustfmt::skip]
const PLAIN: [u32; 34] = [
    0xE3A0_8301, // 800 mov r8, #0x04000000
    0xE3A0_0A0E, // 804 mov r0, #0xe000
    0xE380_0080, // 808 orr r0, r0, #0x80
    0xE288_1C02, // 80c add r1, r8, #0x200
    0xE1C1_00B4, // 810 strh r0, [r1, #4]                    ; EXMEMCNT: the ARM9 owns the cartridge bus
    0xE59F_00AC, // 814 ldr r0, reading
    0xE3A0_1007, // 818 mov r1, #7                           ; read the save chip: command 3, address 0, 4 bytes
    0xEB00_0019, // 81c bl transfer
    0xE59F_60A0, // 820 ldr r6, reading
    0xE596_0003, // 824 ldr r0, [r6, #3]
    0xE596_100B, // 828 ldr r1, [r6, #11]
    0xE150_0001, // 82c cmp r0, r1                           ; the signature, against the one to write
    0x03A0_7B1F, // 830 moveq r7, #0x7c00                    ; saved: colour B (blue)
    0x0A00_0006, // 834 beq paint
    0xE28F_0090, // 838 adr r0, enable                       ; command 6: allow the next write
    0xE3A0_1001, // 83c mov r1, #1
    0xEB00_0010, // 840 bl transfer
    0xE59F_0080, // 844 ldr r0, writing                      ; command 2, address 0, the signature
    0xE3A0_1007, // 848 mov r1, #7
    0xEB00_000D, // 84c bl transfer
    0xE3A0_701F, // 850 mov r7, #0x1f                        ; first run: colour A (red)
    0xE288_1C03, // 854 paint: add r1, r8, #0x300
    0xE59F_0064, // 858 ldr r0, power
    0xE1C1_00B4, // 85c strh r0, [r1, #4]                    ; POWCNT1: both screens on
    0xE3A0_0405, // 860 mov r0, #0x05000000                  ; the backdrops of both screens
    0xE1C0_70B0, // 864 strh r7, [r0]
    0xE280_0B01, // 868 add r0, r0, #0x400
    0xE3A0_7E3E, // 86c mov r7, #0x3e0                       ; the lower screen: green
    0xE1C0_70B0, // 870 strh r7, [r0]
    0xE3A0_0801, // 874 mov r0, #0x10000
    0xE588_0000, // 878 str r0, [r8]                         ; DISPCNT_A: graphics, no layer on
    0xE288_1A01, // 87c add r1, r8, #0x1000
    0xE581_0000, // 880 str r0, [r1]                         ; DISPCNT_B: the same
    0xEAFF_FFFE, // 884 spin: b spin
];

/// What `PLAIN` reads, after `TRANSFER`.
#[rustfmt::skip]
const PLAIN_DATA: [u32; 7] = [
    0x0000_8203, // 8c4 power: .word 0x8203
    0x0200_08D1, // 8c8 reading: .word 0x02000000+read
    0x0200_08D9, // 8cc writing: .word 0x02000000+write
    0x0000_0306, // 8d0 enable: .byte 6
    0x0000_0000, // 8d4 read: .byte 3,0,0,0,0,0,0,0
    0x0000_0200, // 8d8 write: .byte 2,0,0
    0x4854_5248, // 8dc .ascii "HRTH"
];

/// The ARM9 of the game of the buttons writes them to the save chip at every frame.
#[rustfmt::skip]
const BUTTONS: [u32; 28] = [
    0xE3A0_8301, // 800 mov r8, #0x04000000
    0xE3A0_0A0E, // 804 mov r0, #0xe000
    0xE380_0080, // 808 orr r0, r0, #0x80
    0xE288_1C02, // 80c add r1, r8, #0x200
    0xE1C1_00B4, // 810 strh r0, [r1, #4]                    ; EXMEMCNT: the ARM9 owns the cartridge bus
    0xE3A0_5621, // 814 mov r5, #0x02100000                  ; where the ARM7 leaves the buttons
    0xE28F_608C, // 818 adr r6, enable
    0xE1D8_00B4, // 81c frame: ldrh r0, [r8, #4]             ; DISPSTAT: once per vertical blank
    0xE310_0001, // 820 tst r0, #1
    0x1AFF_FFFC, // 824 bne frame
    0xE1D8_00B4, // 828 blank: ldrh r0, [r8, #4]
    0xE310_0001, // 82c tst r0, #1
    0x0AFF_FFFC, // 830 beq blank
    0xE3A0_0006, // 834 mov r0, #6                           ; command 6: allow the next write
    0xE5C6_0000, // 838 strb r0, [r6]
    0xE1A0_0006, // 83c mov r0, r6
    0xE3A0_1001, // 840 mov r1, #1
    0xEB00_0009, // 844 bl transfer
    0xE3A0_0002, // 848 mov r0, #2                           ; command 2, address 0, the buttons
    0xE586_0004, // 84c str r0, [r6, #4]
    0xE1D5_00B0, // 850 ldrh r0, [r5]
    0xE5C6_0007, // 854 strb r0, [r6, #7]
    0xE1A0_0420, // 858 mov r0, r0, lsr #8
    0xE5C6_0008, // 85c strb r0, [r6, #8]
    0xE286_0004, // 860 add r0, r6, #4
    0xE3A0_1005, // 864 mov r1, #5
    0xEB00_0000, // 868 bl transfer
    0xEAFF_FFEA, // 86c b frame
];

/// What `BUTTONS` sends, after `TRANSFER`.
#[rustfmt::skip]
const BUTTONS_DATA: [u32; 3] = [
    0x0000_0000, // 8ac enable: .word 0
    0x0000_0000, // 8b0 .word 0
    0x0000_0000, // 8b4 .word 0
];

/// The ARM7, the only processor wired to the sound, the microphone, the lid and
/// X and Y, plays 440 Hz and leaves at 0x02100000 the buttons, 0 when held, then
/// the lid, 1 when closed, and the microphone, 1 when it hears something.
#[rustfmt::skip]
const BUTTONS_ARM7: [u32; 51] = [
    0xE3A0_8301, // 000 mov r8, #0x04000000
    0xE288_8C01, // 004 add r8, r8, #0x100
    0xE3A0_9621, // 008 mov r9, #0x02100000                  ; where the ARM9 reads the buttons
    0xE288_1C02, // 00c add r1, r8, #0x200
    0xE3A0_0001, // 010 mov r0, #1
    0xE1C1_00B4, // 014 strh r0, [r1, #4]                    ; POWCNT2: the speakers on
    0xE288_1B01, // 018 add r1, r8, #0x400
    0xE59F_009C, // 01c ldr r0, volume
    0xE1C1_00B0, // 020 strh r0, [r1]                        ; SOUNDCNT: on, full volume
    0xE3A0_0C02, // 024 mov r0, #0x200
    0xE1C1_00B4, // 028 strh r0, [r1, #4]                    ; SOUNDBIAS
    0xE288_1D0E, // 02c add r1, r8, #0x380
    0xE59F_008C, // 030 ldr r0, timer
    0xE1C1_00B8, // 034 strh r0, [r1, #8]                    ; SOUND8TMR: 440 Hz
    0xE59F_0088, // 038 ldr r0, tone
    0xE581_0000, // 03c str r0, [r1]                         ; SOUND8CNT: a square wave, both sides
    0xE3A0_5000, // 040 mov r5, #0                           ; loops left since the last sound
    0xE3A0_00E4, // 044 frame: mov r0, #0xe4                 ; touch chip: read the microphone, whose silence is 0x40
    0xEB00_000D, // 048 bl read
    0xE350_0040, // 04c cmp r0, #0x40
    0x13A0_5B01, // 050 movne r5, #0x400                     ; two frames
    0xE255_5001, // 054 subs r5, r5, #1
    0x43A0_5000, // 058 movmi r5, #0
    0xE1D8_43B0, // 05c ldrh r4, [r8, #0x30]                 ; KEYINPUT
    0xE1D8_23B6, // 060 ldrh r2, [r8, #0x36]                 ; EXTKEYIN: X and Y in bits 0 and 1, the lid in bit 7
    0xE202_3003, // 064 and r3, r2, #3
    0xE184_4503, // 068 orr r4, r4, r3, lsl #10
    0xE202_3080, // 06c and r3, r2, #0x80
    0xE184_4283, // 070 orr r4, r4, r3, lsl #5
    0xE355_0000, // 074 cmp r5, #0
    0x1384_4A02, // 078 orrne r4, r4, #0x2000
    0xE589_4000, // 07c str r4, [r9]
    0xEAFF_FFEF, // 080 b frame
    0xE3A0_1C8A, // 084 read: mov r1, #0x8a00                ; SPICNT: touch chip, kept selected
    0xE1C8_1CB0, // 088 strh r1, [r8, #0xc0]
    0xE1C8_0CB2, // 08c strh r0, [r8, #0xc2]
    0xE1D8_1CB0, // 090 busy: ldrh r1, [r8, #0xc0]
    0xE311_0080, // 094 tst r1, #0x80
    0x1AFF_FFFC, // 098 bne busy
    0xE3A0_1C82, // 09c mov r1, #0x8200                      ; SPICNT: touch chip, last byte
    0xE1C8_1CB0, // 0a0 strh r1, [r8, #0xc0]
    0xE3A0_1000, // 0a4 mov r1, #0
    0xE1C8_1CB2, // 0a8 strh r1, [r8, #0xc2]
    0xE1D8_1CB0, // 0ac reply: ldrh r1, [r8, #0xc0]
    0xE311_0080, // 0b0 tst r1, #0x80
    0x1AFF_FFFC, // 0b4 bne reply
    0xE1D8_0CB2, // 0b8 ldrh r0, [r8, #0xc2]
    0xE12F_FF1E, // 0bc bx lr
    0x0000_807F, // 0c0 volume: .word 0x807f
    0x0000_ED68, // 0c4 timer: .word 0xed68
    0xE340_007F, // 0c8 tone: .word 0xe340007f
];

/// Waits 90 frames, for the save to be written, before the program of the ARM7
/// that follows.
#[rustfmt::skip]
const WAIT: [u32; 11] = [
    0xE3A0_8301, // 000 mov r8, #0x04000000
    0xE288_9C01, // 004 add r9, r8, #0x100
    0xE3A0_405A, // 008 mov r4, #90
    0xE1D8_00B4, // 00c frame: ldrh r0, [r8, #4]             ; DISPSTAT: 90 vertical blanks
    0xE310_0001, // 010 tst r0, #1
    0x1AFF_FFFC, // 014 bne frame
    0xE1D8_00B4, // 018 blank: ldrh r0, [r8, #4]
    0xE310_0001, // 01c tst r0, #1
    0x0AFF_FFFC, // 020 beq blank
    0xE254_4001, // 024 subs r4, r4, #1
    0x1AFF_FFF7, // 028 bne frame
];

/// The ARM7, the only processor wired to the power chip, turns the console off.
#[rustfmt::skip]
const POWER_OFF: [u32; 12] = [
    0xE3A0_1B22, // 000 mov r1, #0x8800                      ; SPICNT: power chip, kept selected
    0xE1C9_1CB0, // 004 strh r1, [r9, #0xc0]
    0xE3A0_0000, // 008 mov r0, #0                           ; write its register 0
    0xE1C9_0CB2, // 00c strh r0, [r9, #0xc2]
    0xE1D9_0CB0, // 010 busy: ldrh r0, [r9, #0xc0]
    0xE310_0080, // 014 tst r0, #0x80
    0x1AFF_FFFC, // 018 bne busy
    0xE3A0_1902, // 01c mov r1, #0x8000                      ; SPICNT: power chip, last byte
    0xE1C9_1CB0, // 020 strh r1, [r9, #0xc0]
    0xE3A0_0040, // 024 mov r0, #0x40                        ; turn the console off
    0xE1C9_0CB2, // 028 strh r0, [r9, #0xc2]
    0xEAFF_FFFE, // 02c spin: b spin
];

/// The ARM7 switches to the console's Game Boy Advance mode, which the core does
/// not have.
#[rustfmt::skip]
const GBA_MODE: [u32; 5] = [
    0xE3A0_1301, // 000 mov r1, #0x04000000
    0xE281_1C03, // 004 add r1, r1, #0x300
    0xE3A0_0040, // 008 mov r0, #0x40
    0xE5C1_0001, // 00c strb r0, [r1, #1]                       ; HALTCNT: Game Boy Advance mode
    0xEAFF_FFFE, // 010 spin: b spin
];

/// The game of both screens and the stylus.
fn screens_rom() -> Vec<u8> {
    let arm9 = [&SCREENS[..], &TRANSFER, &SCREENS_DATA].concat();
    rom(&arm9, &TOUCH_ARM7)
}

/// The plain game, with the program of its ARM7.
fn plain_rom(arm7: &[u32]) -> Vec<u8> {
    let arm9 = [&PLAIN[..], &TRANSFER, &PLAIN_DATA].concat();
    rom(&arm9, arm7)
}

/// The game that fills each screen with a colour, for the scenario every core
/// goes through.
pub fn plain() -> Game {
    Game {
        file_name: FILE_NAME,
        rom: plain_rom(&IDLE_ARM7),
        first: &[RED, GREEN],
        again: &[BLUE, GREEN],
        signature_at: |i| i,
    }
}

/// The game that plays a tone and keeps the buttons it reads in the first two
/// bytes of its save chip, 0 when held: A, B, Select, Start, right, left, up,
/// down, R, L, X, Y from bit 0. The lid and the microphone follow, 1 when it is
/// closed and when it hears something.
pub fn buttons_rom() -> Vec<u8> {
    let arm9 = [&BUTTONS[..], &TRANSFER, &BUTTONS_DATA].concat();
    rom(&arm9, &BUTTONS_ARM7)
}

/// A 64 KiB cartridge. Its header leaves out the console maker's logo: a
/// direct boot reads only the checksum field.
fn rom(arm9: &[u32], arm7: &[u32]) -> Vec<u8> {
    let mut rom = vec![0; 0x1_0000];
    rom[..0x0C].copy_from_slice(b"HEARTH TEST\0");
    rom[0x0C..0x10].copy_from_slice(b"HRTH"); // game code
    let size = |words: usize| (words * 4) as u32;
    write_words(
        &mut rom[0x20..],
        &[
            ARM9_FILE as u32,
            ARM9_MEMORY + SECURE_AREA as u32, // entry point
            ARM9_MEMORY,
            SECURE_AREA as u32 + size(arm9.len()),
            ARM7_FILE as u32,
            ARM7_MEMORY, // entry point
            ARM7_MEMORY,
            size(arm7.len()),
        ],
    );
    write_words(&mut rom[0x80..], &[0x1_0000, 0x4000]); // sizes: cartridge, header
    rom[0x15C..0x15E].copy_from_slice(&0xCF56u16.to_le_bytes()); // checksum of the logo
    write_words(&mut rom[ARM9_FILE..], &[DECRYPTED, DECRYPTED]);
    write_words(&mut rom[ARM9_FILE + SECURE_AREA..], arm9);
    write_words(&mut rom[ARM7_FILE..], arm7);
    rom
}

fn write_words(target: &mut [u8], words: &[u32]) {
    for (word, bytes) in words.iter().zip(target.chunks_exact_mut(4)) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
}

/// Frames for the game to start, or for the stylus to reach its picture.
const START_FRAMES: usize = 60;
const REACTION_FRAMES: usize = 6;
/// The time a frame of the console lasts, for the speed of the stylus.
const FRAME: Duration = Duration::from_micros(16_715);

/// Checks the picture of the console, the upper screen above the lower one.
fn check_picture(machine: &Machine, expected: Picture) -> anyhow::Result<()> {
    let picture = &machine.player.picture;
    let (width, height) = SCREEN;
    ensure!(
        picture.len() == (width * 2 * height * 4) as usize,
        "a picture of {} bytes",
        picture.len()
    );
    for (i, pixel) in (0..).zip(picture.chunks_exact(4)) {
        let (x, y) = (i % width, i / width);
        let colour = if y < height {
            expected.upper(y)
        } else {
            expected.lower(x, y - height)
        };
        let seen = [pixel[2], pixel[1], pixel[0]]; // XRGB8888, little-endian
        ensure!(
            seen == colour,
            "{seen:?} at ({x}, {y}), not {colour:?} ({expected:?})"
        );
    }
    Ok(())
}

/// Where the pointer is over a point of the lower screen: from -0x7FFF to
/// 0x7FFF over the whole picture.
fn pointer_at((x, y): (u32, u32)) -> (i16, i16) {
    let axis = |at: u32, size: u32| ((2 * at + 1) * 0x7FFF / size) as i32 - 0x7FFF;
    let (x, y) = (axis(x, SCREEN.0), axis(SCREEN.1 + y, 2 * SCREEN.1));
    (x as i16, y as i16)
}

#[test]
fn both_screens_the_save_and_the_stylus() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut first = Machine::load(MELONDS_DS.name, FILE_NAME, screens_rom(), Vec::new())?;
    first.run(START_FRAMES)?;
    check_picture(
        &first,
        Picture {
            saved: false,
            touched: None,
        },
    )?;
    let save = first
        .core
        .memory(Memory::SaveRam)
        .context("the core exposes no save memory")?
        .to_vec();
    ensure!(save.starts_with(SIGNATURE), "the game was not saved");
    drop(first);

    let mut second = Machine::load(MELONDS_DS.name, FILE_NAME, screens_rom(), Vec::new())?;
    second
        .core
        .memory_mut(Memory::SaveRam)
        .context("the core exposes no save memory")?
        .copy_from_slice(&save);
    second.run(START_FRAMES)?;
    // The middle of a cell in each corner of the screen, and none.
    let cells = [(16, 16), (240, 16), (16, 176), (240, 176)];
    for touched in cells.map(Some).into_iter().chain([None]) {
        second.player.pointer = touched.map(pointer_at);
        second.run(REACTION_FRAMES)?;
        check_picture(
            &second,
            Picture {
                saved: true,
                touched,
            },
        )?;
    }
    Ok(())
}

/// The game of both screens, played with a controller.
struct Play {
    machine: Machine,
    split: Split,
    touch_screen: TouchScreen,
}

impl Play {
    /// The controller and the stylus of the engine manifest, as the game host
    /// sets them up.
    fn start() -> anyhow::Result<Play> {
        let name = MELONDS_DS.name;
        let split = Split::new(&manifest_screens(name)?)?.context("one screen")?;
        let button = manifest_values(name, "--stylus")?
            .first()
            .context("no stylus")?
            .parse()
            .map_err(anyhow::Error::msg)?;
        let stylus = Stylus::new(button, false, split.touch_screen().aspect);
        let pads = vec![controller(name)?];
        let mut machine = Machine::load(MELONDS_DS.name, FILE_NAME, screens_rom(), pads)?;
        machine.run(START_FRAMES)?;
        Ok(Play {
            machine,
            split,
            touch_screen: TouchScreen::new(Some(stylus)),
        })
    }

    fn hold(&mut self, events: &[InputEvent]) {
        for &event in events {
            self.machine.player.pads[0].apply(event);
        }
    }

    /// Runs a frame as the game host does.
    fn frame(&mut self) -> anyhow::Result<()> {
        let pad = self.machine.player.pads[0].pad();
        self.touch_screen.move_stylus(pad, FRAME);
        let (at, touched) = self.touch_screen.state();
        self.machine.player.pointer = touched.then(|| self.split.pointer(at));
        self.machine.run(1)?;
        self.touch_screen.frame_passed();
        Ok(())
    }

    /// Pushes the right stick for a frame.
    fn push_stick(&mut self, x: f32, y: f32) -> anyhow::Result<()> {
        self.hold(&right_stick(x, y));
        self.frame()?;
        self.hold(&right_stick(0.0, 0.0));
        Ok(())
    }

    /// The pixel of the lower screen that the stylus points at.
    fn pointed(&self) -> anyhow::Result<(u32, u32)> {
        let (x, y) = self.touch_screen.mark().context("the stylus is away")?.at;
        let pixel = |at: f64, size: u32| ((at * f64::from(size)) as u32).min(size - 1);
        Ok((pixel(x, SCREEN.0), pixel(y, SCREEN.1)))
    }

    /// The game shows the cell of `touched` once it has had time to.
    fn check(&mut self, touched: Option<(u32, u32)>) -> anyhow::Result<()> {
        for _ in 0..REACTION_FRAMES {
            self.frame()?;
        }
        let saved = false;
        check_picture(&self.machine, Picture { saved, touched })
    }
}

/// The right stick moves the stylus and the manifest's button presses it. Near
/// the middle of the screen, where four cells meet, small steps to the upper
/// left cross the edge of a column and of a row: the game must see each at the
/// very pixel.
#[test]
fn the_stylus_of_the_controller_touches_the_pixel_it_points_at() -> anyhow::Result<()> {
    const STEPS: usize = 12;
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut play = Play::start()?;
    // The first push takes the stylus out; the second goes past the middle,
    // further down than right, so that the column is crossed first.
    play.push_stick(-0.4, -0.4)?;
    ensure!(play.pointed()? == (127, 95), "at {:?}", play.pointed()?);
    play.check(None)?;

    play.push_stick(0.5, 0.7)?;
    play.hold(&[R2.event(true)]);
    let mut cells = Vec::new();
    for _ in 0..STEPS {
        let at = play.pointed()?;
        play.check(Some(at))
            .with_context(|| format!("the stylus is at {at:?}"))?;
        let cell = (at.0 / CELL, at.1 / CELL);
        if cells.last() != Some(&cell) {
            cells.push(cell);
        }
        play.push_stick(-0.4, -0.3)?;
    }
    ensure!(cells == [(4, 3), (3, 3), (3, 2)], "cells {cells:?}");

    play.hold(&[R2.event(false)]);
    play.check(None)
}

/// Starts the plain game with this program for the ARM7, which ends it.
fn start_ending(session: &Session, ending: &[u32]) -> anyhow::Result<harness::Game> {
    let arguments = manifest_arguments(MELONDS_DS.name)?;
    let game = session.start_game(&Launch {
        core: &core_library(MELONDS_DS.name)?,
        system: MELONDS_DS.system,
        file_name: FILE_NAME,
        content: &plain_rom(&[&WAIT, ending].concat()),
        options: &arguments.iter().map(String::as_str).collect::<Vec<_>>(),
        cache: None,
    })?;
    game.connect()?;
    Ok(game)
}

fn check_saved(session: &Session) -> anyhow::Result<()> {
    let save = hearth_test_save::saved_ram(&session.save_dir()?).context("no save")?;
    ensure!(save.starts_with(SIGNATURE), "the game was not saved");
    Ok(())
}

/// A game that turns the console off ends the game host as the player would.
#[test]
fn a_game_that_turns_the_console_off_ends_with_its_save() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = start_ending(&session, &POWER_OFF)?;
    ensure!(game.exit_code()? == 0, "log:\n{}", game.log());
    check_saved(&session)
}

/// A console that cannot go on is a crash, not the end of the game: the shell
/// tells the player. What the game had saved stays.
#[test]
fn a_console_that_cannot_go_on_is_a_crash() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let session = Session::start()?;
    let mut game = start_ending(&session, &GBA_MODE)?;
    let status = game.wait_exit()?;
    ensure!(
        status.signal() == Some(libc::SIGABRT),
        "{status}; log:\n{}",
        game.log()
    );
    check_saved(&session)
}

/// A file the core cannot play ends the host with the status the shell explains,
/// before anything is shown. For the last two the core had a screen of its own,
/// which a patch removes.
#[test]
fn a_game_that_cannot_start_is_refused() -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let library = core_library(MELONDS_DS.name)?;
    let arguments = manifest_arguments(MELONDS_DS.name)?;
    let options: Vec<_> = arguments.iter().map(String::as_str).collect();

    let whole = plain().rom;
    let changed = |change: fn(&mut Vec<u8>)| {
        let mut rom = whole.clone();
        change(&mut rom);
        rom
    };
    let files = [
        ("a truncated file", changed(|rom| rom.truncate(0x100))),
        ("a damaged header", changed(|rom| rom[..0x200].fill(0xA5))),
        (
            "an encrypted game, which needs the console's BIOS",
            changed(|rom| rom[ARM9_FILE..ARM9_FILE + 8].fill(0xA5)),
        ),
        (
            "a game for the DSi only",
            changed(|rom| {
                rom[0x12] = 0x03; // console: DSi only
                rom[0x1C] = 0x02; // encrypted for the DSi, as every game sold for it
            }),
        ),
    ];
    let session = Session::start()?;
    for (what, content) in files {
        let mut game = session.start_game(&Launch {
            core: &library,
            system: MELONDS_DS.system,
            file_name: FILE_NAME,
            content: &content,
            options: &options,
            cache: None,
        })?;
        let status = game.exit_code().context(what)?;
        ensure!(status == 2, "{what}: status {status}; log:\n{}", game.log());
    }
    Ok(())
}
