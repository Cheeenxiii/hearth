//! The test games, one per system, written here from a few instructions of
//! machine code. Each one reads its battery RAM at boot: when the signature
//! is there it fills the screen with colour B, otherwise it writes the
//! signature and fills the screen with colour A. No third-party game is
//! stored or downloaded, and the test controls every byte the core sees.

/// The bytes the games keep in their battery RAM.
pub const SIGNATURE: &[u8; 4] = b"HRTH";

/// A colour as the headless output shows it.
pub type Rgb = [u8; 3];

pub const BLACK: Rgb = [0, 0, 0];

/// Where a game was sold, which sets the speed of the console it expects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    /// NTSC, about 60 frames per second.
    America,
    /// PAL, about 50 frames per second.
    Europe,
}

/// A test game and what it looks like to the test.
pub struct Game {
    /// Name of the game file; its extension tells the core the system.
    pub file_name: &'static str,
    pub rom: Vec<u8>,
    /// The picture of a first run, colour A: a colour for each screen of the
    /// console.
    pub first: &'static [Rgb],
    /// The picture of a run that finds the signature: colour B.
    pub again: &'static [Rgb],
    /// Where byte `i` of the signature is in the save memory the core
    /// exposes.
    pub signature_at: fn(usize) -> usize,
}

impl Game {
    /// Whether the core's save memory holds the signature.
    pub fn is_saved(&self, save_ram: &[u8]) -> bool {
        SIGNATURE
            .iter()
            .enumerate()
            .all(|(i, &byte)| save_ram.get((self.signature_at)(i)) == Some(&byte))
    }
}

/// An iNES file, mapper 0, whose program is at $C000, with battery-backed RAM
/// at $6000.
pub fn nes_rom(program: &[u8], region: Region) -> Vec<u8> {
    let mut program_bank = vec![0; 0x4000];
    program_bank[..program.len()].copy_from_slice(program);
    // Interrupt vectors: NMI, reset and IRQ all start the program.
    let [entry_lo, entry_hi] = 0xC000u16.to_le_bytes();
    program_bank[0x3FFA..]
        .copy_from_slice(&[entry_lo, entry_hi, entry_lo, entry_hi, entry_lo, entry_hi]);

    let mut rom = Vec::from(*b"NES\x1A");
    rom.extend_from_slice(&[
        1,    // 16 KiB of program
        1,    // 8 KiB of tiles, all blank: the picture is the backdrop
        0x02, // battery-backed RAM
        0,
        0,
        u8::from(region == Region::Europe), // television system
        0,
        0,
        0,
        0,
        0,
        0,
    ]);
    rom.extend_from_slice(&program_bank);
    rom.extend_from_slice(&[0; 0x2000]);
    rom
}

/// A NES game: iNES file, mapper 0 with one 16 KiB program bank at $C000,
/// battery-backed RAM at $6000.
///
/// The colours are entries of the NES palette: $16 and $1A, which the core's
/// default palette maps to #B53120 and #0C9300.
pub fn nes() -> Game {
    const RED: u8 = 0x16;
    const GREEN: u8 = 0x1A;
    // Addresses in the program, which starts at $C000.
    const PAINT: u16 = 0xC036;
    const SPIN: u16 = 0xC04E;
    const SIGNATURE_AT: u16 = 0xC051;
    let [paint_lo, paint_hi] = PAINT.to_le_bytes();
    let [spin_lo, spin_hi] = SPIN.to_le_bytes();
    let [sig_lo, sig_hi] = SIGNATURE_AT.to_le_bytes();

    #[rustfmt::skip]
    let program = [
        &[0x78][..],                       // c000 sei
        &[0xD8],                           // c001 cld
        &[0xA2, 0xFF],                     // c002 ldx #$ff
        &[0x9A],                           // c004 txs
        &[0xA9, 0x00],                     // c005 lda #$00
        &[0x8D, 0x00, 0x20],               // c007 sta $2000     ; no NMI
        &[0x8D, 0x01, 0x20],               // c00a sta $2001     ; rendering off
        &[0x2C, 0x02, 0x20],               // c00d wait1: bit $2002
        &[0x10, 0xFB],                     // c010 bpl wait1     ; the PPU warms up
        &[0x2C, 0x02, 0x20],               // c012 wait2: bit $2002
        &[0x10, 0xFB],                     // c015 bpl wait2     ; for two vblanks
        &[0xA2, 0x03],                     // c017 ldx #$03
        &[0xBD, 0x00, 0x60],               // c019 check: lda $6000,x
        &[0xDD, sig_lo, sig_hi],           // c01c cmp signature,x
        &[0xD0, 0x08],                     // c01f bne fresh
        &[0xCA],                           // c021 dex
        &[0x10, 0xF5],                     // c022 bpl check
        &[0xA0, GREEN],                    // c024 ldy #GREEN    ; saved: colour B
        &[0x4C, paint_lo, paint_hi],       // c026 jmp paint
        &[0xA2, 0x03],                     // c029 fresh: ldx #$03
        &[0xBD, sig_lo, sig_hi],           // c02b write: lda signature,x
        &[0x9D, 0x00, 0x60],               // c02e sta $6000,x
        &[0xCA],                           // c031 dex
        &[0x10, 0xF7],                     // c032 bpl write
        &[0xA0, RED],                      // c034 ldy #RED      ; first run: colour A
        &[0xA9, 0x3F],                     // c036 paint: lda #$3f
        &[0x8D, 0x06, 0x20],               // c038 sta $2006
        &[0xA9, 0x00],                     // c03b lda #$00
        &[0x8D, 0x06, 0x20],               // c03d sta $2006     ; PPU address $3f00
        &[0x8C, 0x07, 0x20],               // c040 sty $2007     ; the backdrop colour
        &[0x8D, 0x06, 0x20],               // c043 sta $2006
        &[0x8D, 0x06, 0x20],               // c046 sta $2006     ; PPU address $0000
        &[0xA9, 0x0A],                     // c049 lda #$0a
        &[0x8D, 0x01, 0x20],               // c04b sta $2001     ; background on
        &[0x4C, spin_lo, spin_hi],         // c04e spin: jmp spin
        SIGNATURE,                         // c051 signature
    ]
    .concat();

    Game {
        file_name: "game.nes",
        rom: nes_rom(&program, Region::America),
        first: &[[0xB5, 0x31, 0x20]],
        again: &[[0x0C, 0x93, 0x00]],
        signature_at: |i| i,
    }
}

/// A LoROM file whose program is at $8000 of bank $00, with 2 KiB of
/// battery-backed RAM at $70:0000.
pub fn snes_rom(program: &[u8], region: Region) -> Vec<u8> {
    let mut rom = vec![0; 0x8000];
    rom[..program.len()].copy_from_slice(program);
    // Internal header at $ffc0 (file offset $7fc0).
    let header = &mut rom[0x7FC0..0x8000];
    header[..21].copy_from_slice(b"HEARTH TEST          ");
    header[0x15] = 0x20; // LoROM, slow
    header[0x16] = 0x02; // ROM, RAM and battery
    header[0x17] = 0x05; // 32 KiB of ROM
    header[0x18] = 0x01; // 2 KiB of RAM
    header[0x19] = match region {
        Region::America => 0x01,
        Region::Europe => 0x02,
    };
    // Every vector, native and emulation (reset included), starts the
    // program, which never enables interrupts.
    for vector in [0x24, 0x26, 0x28, 0x2A, 0x2E, 0x34, 0x38, 0x3A, 0x3C, 0x3E] {
        header[vector..vector + 2].copy_from_slice(&0x8000u16.to_le_bytes());
    }
    // The checksum covers the file with its own field counted as $ff,$ff,$00,$00.
    header[0x1C..0x20].copy_from_slice(&[0xFF, 0xFF, 0x00, 0x00]);
    let checksum = rom.iter().map(|&b| u32::from(b)).sum::<u32>() as u16;
    let header = &mut rom[0x7FC0..0x8000];
    header[0x1C..0x1E].copy_from_slice(&(!checksum).to_le_bytes());
    header[0x1E..0x20].copy_from_slice(&checksum.to_le_bytes());
    rom
}

/// A Super NES game: LoROM, 32 KiB, 2 KiB of battery-backed SRAM at $70:0000.
///
/// The backdrop colours are 15-bit BGR values whose components are 0 or 31,
/// which the core shows as exactly 0 or 255.
pub fn snes() -> Game {
    const RED: u16 = 0x001F;
    const BLUE: u16 = 0x7C00;
    // Address in the program, which starts at $8000 of bank $00.
    const SIGNATURE_AT: u16 = 0x804A;
    let [sig_lo, sig_hi] = SIGNATURE_AT.to_le_bytes();
    let [red_lo, red_hi] = RED.to_le_bytes();
    let [blue_lo, blue_hi] = BLUE.to_le_bytes();

    #[rustfmt::skip]
    let program = [
        &[0x78][..],                       // 8000 sei
        &[0x18],                           // 8001 clc
        &[0xFB],                           // 8002 xce           ; native mode, 8-bit registers
        &[0xA9, 0x8F],                     // 8003 lda #$8f
        &[0x8D, 0x00, 0x21],               // 8005 sta $2100     ; forced blank
        &[0xA2, 0x03],                     // 8008 ldx #$03
        &[0xBF, 0x00, 0x00, 0x70],         // 800a check: lda $700000,x
        &[0xDF, sig_lo, sig_hi, 0x00],     // 800e cmp signature,x
        &[0xD0, 0x09],                     // 8012 bne fresh
        &[0xCA],                           // 8014 dex
        &[0x10, 0xF3],                     // 8015 bpl check
        &[0xA0, blue_lo],                  // 8017 ldy #<BLUE    ; saved: colour B
        &[0xA2, blue_hi],                  // 8019 ldx #>BLUE
        &[0x80, 0x11],                     // 801b bra paint
        &[0xA2, 0x03],                     // 801d fresh: ldx #$03
        &[0xBF, sig_lo, sig_hi, 0x00],     // 801f write: lda signature,x
        &[0x9F, 0x00, 0x00, 0x70],         // 8023 sta $700000,x
        &[0xCA],                           // 8027 dex
        &[0x10, 0xF5],                     // 8028 bpl write
        &[0xA0, red_lo],                   // 802a ldy #<RED     ; first run: colour A
        &[0xA2, red_hi],                   // 802c ldx #>RED
        &[0x9C, 0x21, 0x21],               // 802e paint: stz $2121  ; CGRAM address 0
        &[0x8C, 0x22, 0x21],               // 8031 sty $2122
        &[0x8E, 0x22, 0x21],               // 8034 stx $2122     ; the backdrop colour
        &[0x9C, 0x2C, 0x21],               // 8037 stz $212c     ; no layer on the main screen
        &[0x9C, 0x2D, 0x21],               // 803a stz $212d     ; nor on the sub screen
        &[0x9C, 0x30, 0x21],               // 803d stz $2130     ; no colour math
        &[0x9C, 0x31, 0x21],               // 8040 stz $2131
        &[0xA9, 0x0F],                     // 8043 lda #$0f
        &[0x8D, 0x00, 0x21],               // 8045 sta $2100     ; screen on, full brightness
        &[0x80, 0xFE],                     // 8048 spin: bra spin
        SIGNATURE,                         // 804a signature
    ]
    .concat();

    Game {
        file_name: "game.sfc",
        rom: snes_rom(&program, Region::America),
        first: &[[0xFF, 0x00, 0x00]],
        again: &[[0x00, 0x00, 0xFF]],
        signature_at: |i| i,
    }
}

/// A cartridge whose program is at $080000c0.
pub fn gba_rom(program: &[u32]) -> Vec<u8> {
    let mut rom = vec![0; 0x200];
    // 0x00: b 0xc0
    rom[..4].copy_from_slice(&0xEA00_002Eu32.to_le_bytes());
    rom[0xA0..0xAC].copy_from_slice(b"HEARTH TEST\0");
    rom[0xAC..0xB0].copy_from_slice(b"AHTE"); // game code
    rom[0xB0..0xB2].copy_from_slice(b"00"); // maker code
    rom[0xB2] = 0x96; // fixed value
    // Complement check of the header bytes $a0..$bc.
    let sum = rom[0xA0..0xBD]
        .iter()
        .fold(0u8, |sum, &b| sum.wrapping_add(b));
    rom[0xBD] = 0u8.wrapping_sub(0x19).wrapping_sub(sum);
    for (word, bytes) in program.iter().zip(rom[0xC0..].chunks_exact_mut(4)) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    rom
}

/// A Game Boy Advance game: a cartridge header and ARM code at $08000000.
///
/// The backdrop colours are 15-bit BGR values whose components are 0 or 31,
/// which the core's 5-6-5 output shows as exactly 0 or 255. mGBA's
/// replacement BIOS skips the boot screen and does not check the Nintendo
/// logo (left blank here): the core recognises a ROM by the branch at offset
/// 0 and the fixed value $96 at $b2, and detects the save type from the
/// first access to the SRAM region. It does not read the "SRAM_V" library
/// marker that commercial games carry.
pub fn gba() -> Game {
    #[rustfmt::skip]
    let program: [u32; 25] = [
        0xE3A0_140E, // 0c0 mov     r1, #0x0e000000   ; the SRAM
        0xE5D1_2000, // 0c4 ldrb    r2, [r1]
        0xE352_0048, // 0c8 cmp     r2, #'H'
        0x05D1_2001, // 0cc ldreqb  r2, [r1, #1]
        0x0352_0052, // 0d0 cmpeq   r2, #'R'
        0x05D1_2002, // 0d4 ldreqb  r2, [r1, #2]
        0x0352_0054, // 0d8 cmpeq   r2, #'T'
        0x05D1_2003, // 0dc ldreqb  r2, [r1, #3]
        0x0352_0048, // 0e0 cmpeq   r2, #'H'
        0x03A0_3B1F, // 0e4 moveq   r3, #0x7c00       ; saved: colour B (blue)
        0x13A0_301F, // 0e8 movne   r3, #0x1f         ; first run: colour A (red)
        0x13A0_2048, // 0ec movne   r2, #'H'
        0x15C1_2000, // 0f0 strneb  r2, [r1]
        0x13A0_2052, // 0f4 movne   r2, #'R'
        0x15C1_2001, // 0f8 strneb  r2, [r1, #1]
        0x13A0_2054, // 0fc movne   r2, #'T'
        0x15C1_2002, // 100 strneb  r2, [r1, #2]
        0x13A0_2048, // 104 movne   r2, #'H'
        0x15C1_2003, // 108 strneb  r2, [r1, #3]
        0xE3A0_0405, // 10c mov     r0, #0x05000000   ; palette RAM
        0xE1C0_30B0, // 110 strh    r3, [r0]          ; backdrop colour
        0xE3A0_0404, // 114 mov     r0, #0x04000000   ; I/O registers
        0xE3A0_2000, // 118 mov     r2, #0
        0xE1C0_20B0, // 11c strh    r2, [r0]          ; DISPCNT: mode 0, no layer on
        0xEAFF_FFFE, // 120 spin: b spin
    ];

    Game {
        file_name: "game.gba",
        rom: gba_rom(&program),
        first: &[[0xFF, 0x00, 0x00]],
        again: &[[0x00, 0x00, 0xFF]],
        signature_at: |i| i,
    }
}

/// A 1 KiB cartridge whose program is at $200, with 8 KiB of battery-backed RAM
/// on the odd bytes from $200001.
pub fn md_rom(program: &[u8], region: Region) -> Vec<u8> {
    const SIZE: usize = 0x400;
    let mut rom = vec![0; SIZE];
    // Vectors: the stack pointer, then every exception starts the program.
    rom[..4].copy_from_slice(&0x00FF_FE00u32.to_be_bytes());
    for vector in rom[4..0x100].chunks_exact_mut(4) {
        vector.copy_from_slice(&0x200u32.to_be_bytes());
    }
    let text = |rom: &mut [u8], at: usize, len: usize, text: &[u8]| {
        rom[at..at + len].fill(b' ');
        rom[at..at + text.len()].copy_from_slice(text);
    };
    text(&mut rom, 0x100, 16, b"SEGA MEGA DRIVE");
    text(&mut rom, 0x110, 16, b"(C)HRTH 2026.DEC");
    text(&mut rom, 0x120, 48, b"HEARTH TEST");
    text(&mut rom, 0x150, 48, b"HEARTH TEST");
    text(&mut rom, 0x180, 14, b"GM 00000000-00");
    text(&mut rom, 0x190, 16, b"J");
    rom[0x1A4..0x1A8].copy_from_slice(&(SIZE as u32 - 1).to_be_bytes()); // ROM end
    rom[0x1A8..0x1AC].copy_from_slice(&0x00FF_0000u32.to_be_bytes()); // work RAM
    rom[0x1AC..0x1B0].copy_from_slice(&0x00FF_FFFFu32.to_be_bytes());
    // Backup RAM: "RA", battery-backed, on odd addresses.
    rom[0x1B0..0x1B4].copy_from_slice(&[b'R', b'A', 0xF8, 0x20]);
    rom[0x1B4..0x1B8].copy_from_slice(&0x0020_0001u32.to_be_bytes());
    rom[0x1B8..0x1BC].copy_from_slice(&0x0020_3FFFu32.to_be_bytes());
    text(&mut rom, 0x1BC, 12, b"");
    text(&mut rom, 0x1C8, 40, b"");
    let sold_in: &[u8] = match region {
        Region::America => b"U",
        Region::Europe => b"E",
    };
    text(&mut rom, 0x1F0, 16, sold_in);
    rom[0x200..0x200 + program.len()].copy_from_slice(program);
    let checksum = rom[0x200..].chunks_exact(2).fold(0u16, |sum, word| {
        sum.wrapping_add(u16::from_be_bytes([word[0], word[1]]))
    });
    rom[0x18E..0x190].copy_from_slice(&checksum.to_be_bytes());
    rom
}

/// A Mega Drive game: a 1 KiB cartridge with the "SEGA" header, the "RA"
/// declaration of 8 KiB of battery-backed SRAM on the odd bytes of
/// $200000-$203fff, and 68000 code, for an NTSC console.
///
/// The backdrop colours are 9-bit BBBGGGRRR values whose components are 0 or
/// 7, which the core shows as exactly 0 or 255.
pub fn md() -> Game {
    const RED: u16 = 0x000E;
    const GREEN: u16 = 0x00E0;
    let [green_hi, green_lo] = GREEN.to_be_bytes();
    let [red_hi, red_lo] = RED.to_be_bytes();

    #[rustfmt::skip]
    let program = [
        &[0x46, 0xFC, 0x27, 0x00][..],                               // 200 move.w #$2700, sr
        &[0x10, 0x39, 0x00, 0xA1, 0x00, 0x01],                       // 204 move.b $a10001, d0   ; hardware version
        &[0x02, 0x00, 0x00, 0x0F],                                   // 20a andi.b #$0f, d0
        &[0x67, 0x0A],                                               // 20e beq.s no_tmss
        &[0x23, 0xFC, 0x53, 0x45, 0x47, 0x41, 0x00, 0xA1, 0x40, 0x00], // 210 move.l #'SEGA', $a14000 ; unlock the VDP
        &[0x33, 0xFC, 0x80, 0x04, 0x00, 0xC0, 0x00, 0x04],           // 21a no_tmss: move.w #$8004, $c00004 ; register 0
        &[0x33, 0xFC, 0x81, 0x44, 0x00, 0xC0, 0x00, 0x04],           // 222 move.w #$8144, $c00004 ; register 1: display on
        &[0x33, 0xFC, 0x8C, 0x81, 0x00, 0xC0, 0x00, 0x04],           // 22a move.w #$8c81, $c00004 ; register 12: 320 pixels wide
        &[0x33, 0xFC, 0x8F, 0x02, 0x00, 0xC0, 0x00, 0x04],           // 232 move.w #$8f02, $c00004 ; register 15: auto-increment 2
        &[0x13, 0xFC, 0x00, 0x01, 0x00, 0xA1, 0x30, 0xF1],           // 23a move.b #1, $a130f1   ; map the SRAM
        &[0x41, 0xF9, 0x00, 0x20, 0x00, 0x01],                       // 242 lea $200001, a0
        &[0x43, 0xFA, 0x00, 0x40],                                   // 248 lea signature(pc), a1
        &[0x70, 0x03],                                               // 24c moveq #3, d0
        &[0x14, 0x10],                                               // 24e check: move.b (a0), d2
        &[0xB4, 0x19],                                               // 250 cmp.b (a1)+, d2
        &[0x66, 0x0C],                                               // 252 bne fresh
        &[0x54, 0x88],                                               // 254 addq.l #2, a0
        &[0x51, 0xC8, 0xFF, 0xF6],                                   // 256 dbra d0, check
        &[0x32, 0x3C, green_hi, green_lo],                           // 25a move.w #GREEN, d1  ; saved: colour B
        &[0x60, 0x18],                                               // 25e bra paint
        &[0x41, 0xF9, 0x00, 0x20, 0x00, 0x01],                       // 260 fresh: lea $200001, a0
        &[0x43, 0xFA, 0x00, 0x22],                                   // 266 lea signature(pc), a1
        &[0x70, 0x03],                                               // 26a moveq #3, d0
        &[0x10, 0x99],                                               // 26c write: move.b (a1)+, (a0)
        &[0x54, 0x88],                                               // 26e addq.l #2, a0
        &[0x51, 0xC8, 0xFF, 0xFA],                                   // 270 dbra d0, write
        &[0x32, 0x3C, red_hi, red_lo],                               // 274 move.w #RED, d1     ; first run: colour A
        &[0x23, 0xFC, 0xC0, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x04], // 278 paint: move.l #$c0000000, $c00004 ; CRAM address 0
        &[0x33, 0xC1, 0x00, 0xC0, 0x00, 0x00],                       // 282 move.w d1, $c00000  ; the backdrop colour
        &[0x60, 0xFE],                                               // 288 spin: bra spin
        SIGNATURE,                                                   // 28a signature
    ]
    .concat();

    Game {
        file_name: "game.md",
        rom: md_rom(&program, Region::America),
        first: &[[0xFF, 0x00, 0x00]],
        again: &[[0x00, 0xFF, 0x00]],
        // Only odd addresses are backed, so the save memory is 16 KiB with
        // each byte of the SRAM at an odd offset.
        signature_at: |i| 2 * i + 1,
    }
}

/// The board of a Game Boy cartridge with a battery, as its header names it.
#[derive(Clone, Copy, Debug)]
pub enum GameBoyBoard {
    /// MBC5: battery RAM alone.
    Mbc5 = 0x1B,
    /// MBC3 with its clock.
    Mbc3Clock = 0x10,
    /// HuC3, whose clock is of another kind.
    Huc3 = 0xFE,
}

/// The console a Game Boy cartridge is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameBoy {
    Original,
    Color,
}

/// A 32 KiB cartridge whose program is at $0150, with 8 KiB of battery-backed
/// RAM at $a000. The place of the logo is left blank: SameBoy's boot ROMs do
/// not check it.
pub fn game_boy_rom(program: &[u8], console: GameBoy, board: GameBoyBoard) -> Vec<u8> {
    let mut rom = vec![0; 0x8000];
    rom[0x100..0x104].copy_from_slice(&[0x00, 0xC3, 0x50, 0x01]); // nop; jp $0150
    rom[0x134..0x13F].copy_from_slice(b"HEARTH TEST");
    rom[0x143] = match console {
        GameBoy::Original => 0x00,
        GameBoy::Color => 0xC0,
    };
    rom[0x147] = board as u8;
    rom[0x149] = 0x02; // 8 KiB of RAM
    rom[0x14D] = rom[0x134..0x14D]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
    rom[0x150..0x150 + program.len()].copy_from_slice(program);
    rom
}

/// A Game Boy game that shows `first` or `again` as the colour of its blank
/// background, set by `paint` from the registers b and c.
fn game_boy_program(first: u16, again: u16, paint: &[u8]) -> Vec<u8> {
    // Address in the program, which starts at $0150.
    const SIGNATURE_AT: u16 = 0x0153;
    let [sig_lo, sig_hi] = SIGNATURE_AT.to_le_bytes();
    let [first_lo, first_hi] = first.to_le_bytes();
    let [again_lo, again_hi] = again.to_le_bytes();
    #[rustfmt::skip]
    let program = [
        &[0xC3, 0x57, 0x01][..],     // 150 jp start
        SIGNATURE,                   // 153 signature
        &[0xF3],                     // 157 start: di
        &[0x3E, 0x0A],               // 158 ld a, $0a
        &[0xEA, 0x00, 0x00],         // 15a ld [$0000], a  ; the battery RAM on
        &[0x21, 0x00, 0xA0],         // 15d ld hl, $a000
        &[0x11, sig_lo, sig_hi],     // 160 ld de, signature
        &[0x06, 0x04],               // 163 ld b, 4
        &[0x1A],                     // 165 check: ld a, [de]
        &[0xBE],                     // 166 cp [hl]
        &[0x20, 0x0A],               // 167 jr nz, fresh
        &[0x13],                     // 169 inc de
        &[0x23],                     // 16a inc hl
        &[0x05],                     // 16b dec b
        &[0x20, 0xF7],               // 16c jr nz, check
        &[0x01, again_lo, again_hi], // 16e ld bc, again   ; saved: colour B
        &[0x18, 0x10],               // 171 jr paint
        &[0x21, 0x00, 0xA0],         // 173 fresh: ld hl, $a000
        &[0x11, sig_lo, sig_hi],     // 176 ld de, signature
        &[0x06, 0x04],               // 179 ld b, 4
        &[0x1A],                     // 17b write: ld a, [de]
        &[0x22],                     // 17c ld [hl+], a
        &[0x13],                     // 17d inc de
        &[0x05],                     // 17e dec b
        &[0x20, 0xFA],               // 17f jr nz, write
        &[0x01, first_lo, first_hi], // 181 ld bc, first   ; first run: colour A
        &[0xF0, 0x44],               // 184 paint: ldh a, [$ff44]
        &[0xFE, 0x90],               // 186 cp 144
        &[0x20, 0xFA],               // 188 jr nz, paint   ; the screen goes off between frames
        &[0xAF],                     // 18a xor a
        &[0xE0, 0x40],               // 18b ldh [$ff40], a ; screen off
        paint,
        &[0x3E, 0x99],               // ld a, $99
        &[0xE0, 0x40],               // ldh [$ff40], a ; screen on, the map at $9c00, all of tile 0
        &[0x18, 0xFE],               // spin: jr spin
    ]
    .concat();
    program
}

/// A Game Boy game, in two of the four shades of the console: SameBoy shows
/// them as greys.
pub fn game_boy() -> Game {
    const DARK: u16 = 2;
    const LIGHT: u16 = 1;
    let paint = [
        0x79, // ld a, c
        0xE0, 0x47, // ldh [$ff47], a ; the shade of colour 0
    ];
    Game {
        file_name: "game.gb",
        rom: game_boy_rom(
            &game_boy_program(DARK, LIGHT, &paint),
            GameBoy::Original,
            GameBoyBoard::Mbc5,
        ),
        first: &[[0x55, 0x55, 0x55]],
        again: &[[0xAA, 0xAA, 0xAA]],
        signature_at: |i| i,
    }
}

/// A Game Boy Color game. The colours are 15-bit BGR values, which SameBoy
/// shows as the console's screen did rather than as they are written.
pub fn game_boy_color() -> Game {
    const RED: u16 = 0x001F;
    const BLUE: u16 = 0x7C00;
    let paint = [
        0x3E, 0x80, // ld a, $80
        0xE0, 0x68, // ldh [$ff68], a ; background palette 0, colour 0
        0x79, // ld a, c
        0xE0, 0x69, // ldh [$ff69], a
        0x78, // ld a, b
        0xE0, 0x69, // ldh [$ff69], a
    ];
    Game {
        file_name: "game.gbc",
        rom: game_boy_rom(
            &game_boy_program(RED, BLUE, &paint),
            GameBoy::Color,
            GameBoyBoard::Mbc5,
        ),
        first: &[[0xFF, 0x00, 0x00]],
        again: &[[0x00, 0x6B, 0xFF]],
        signature_at: |i| i,
    }
}

/// The consoles that Gearsystem runs, by the code of their games sold outside
/// Japan in the header of the cartridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sega8Bit {
    MasterSystem = 4,
    GameGear = 6,
}

/// Where a Master System or Game Gear program goes on after the handler of the
/// Pause button.
pub const SEGA_8_BIT_ENTRY: u16 = 0x0070;

/// A cartridge of 64 KiB with battery RAM, which the program finds at $8000
/// once it has turned it on. `pause` runs when the player presses the Pause
/// button of a Master System, and `program` is at [`SEGA_8_BIT_ENTRY`].
///
/// The header does not tell a European game from an American one: the core
/// knows those made for 50 Hz by their checksum, so one is given that of such
/// a game.
pub fn sega_8_bit_rom(pause: &[u8], program: &[u8], console: Sega8Bit, region: Region) -> Vec<u8> {
    /// The CRC-32 of the European "Alien 3" for the Master System.
    const EUROPEAN: u32 = 0xB618_B144;
    const PAUSE: usize = 0x0066;
    const HEADER: usize = 0x7FF0;
    let [entry_lo, entry_hi] = SEGA_8_BIT_ENTRY.to_le_bytes();
    let entry = usize::from(SEGA_8_BIT_ENTRY);
    assert!(PAUSE + pause.len() <= entry);

    let mut rom = vec![0; 0x1_0000];
    rom[..7].copy_from_slice(&[
        0xF3, // di
        0x31, 0xF0, 0xDF, // ld sp, $dff0
        0xC3, entry_lo, entry_hi, // jp entry
    ]);
    rom[PAUSE..PAUSE + pause.len()].copy_from_slice(pause);
    rom[entry..entry + program.len()].copy_from_slice(program);
    rom[HEADER..HEADER + 8].copy_from_slice(b"TMR SEGA");
    rom[HEADER + 15] = (console as u8) << 4 | 0x0E; // 64 KiB
    if region == Region::Europe {
        set_crc32(&mut rom, EUROPEAN);
    }
    rom
}

/// Changes the last four bytes of `rom` to give it the checksum `wanted`, by
/// which Gearsystem knows what is special about a game.
pub fn set_crc32(rom: &mut [u8], wanted: u32) {
    const POLYNOMIAL: u32 = 0xEDB8_8320;
    let free = rom.len() - 4;
    // The checksum runs backwards from `wanted` over four zeros. The bytes are
    // what separates the register it finds from the one the rest of the file gives.
    let mut register = !wanted;
    for _ in 0..32 {
        register = if register >> 31 == 1 {
            (register ^ POLYNOMIAL) << 1 | 1
        } else {
            register << 1
        };
    }
    let reached = !crc32fast::hash(&rom[..free]);
    rom[free..].copy_from_slice(&(register ^ reached).to_le_bytes());
}

/// A game that fills the screen with `first` or `again`, a colour as two bytes
/// of the palette.
fn sega_8_bit_game(console: Sega8Bit, first: [u8; 2], again: [u8; 2]) -> Vec<u8> {
    const RETURN: [u8; 2] = [0xED, 0x45]; // retn
    // Address in the program.
    const SIGNATURE_AT: u16 = 0x0073;
    let [sig_lo, sig_hi] = SIGNATURE_AT.to_le_bytes();
    let ([first_lo, first_hi], [again_lo, again_hi]) = (first, again);
    #[rustfmt::skip]
    let program = [
        &[0xC3, 0x77, 0x00][..],     // 070 jp start
        SIGNATURE,                   // 073 signature
        &[0x3E, 0x08],               // 077 start: ld a, $08
        &[0x32, 0xFC, 0xFF],         // 079 ld [$fffc], a  ; the battery RAM on
        &[0x21, 0x00, 0x80],         // 07c ld hl, $8000
        &[0x11, sig_lo, sig_hi],     // 07f ld de, signature
        &[0x06, 0x04],               // 082 ld b, 4
        &[0x1A],                     // 084 check: ld a, [de]
        &[0xBE],                     // 085 cp [hl]
        &[0x20, 0x09],               // 086 jr nz, fresh
        &[0x13],                     // 088 inc de
        &[0x23],                     // 089 inc hl
        &[0x10, 0xF8],               // 08a djnz check
        &[0x21, again_lo, again_hi], // 08c ld hl, again   ; saved: colour B
        &[0x18, 0x0E],               // 08f jr paint
        &[0x21, sig_lo, sig_hi],     // 091 fresh: ld hl, signature
        &[0x11, 0x00, 0x80],         // 094 ld de, $8000
        &[0x01, 0x04, 0x00],         // 097 ld bc, 4
        &[0xED, 0xB0],               // 09a ldir
        &[0x21, first_lo, first_hi], // 09c ld hl, first   ; first run: colour A
        &[0xAF],                     // 09f paint: xor a
        &[0xD3, 0xBF],               // 0a0 out [$bf], a
        &[0x3E, 0xC0],               // 0a2 ld a, $c0
        &[0xD3, 0xBF],               // 0a4 out [$bf], a   ; palette address 0
        &[0x06, 0x20],               // 0a6 ld b, 32
        &[0x7D],                     // 0a8 colour: ld a, l
        &[0xD3, 0xBE],               // 0a9 out [$be], a
        &[0x7C],                     // 0ab ld a, h
        &[0xD3, 0xBE],               // 0ac out [$be], a
        &[0x10, 0xF8],               // 0ae djnz colour
        &[0x3E, 0x04],               // 0b0 ld a, $04
        &[0xD3, 0xBF],               // 0b2 out [$bf], a
        &[0x3E, 0x80],               // 0b4 ld a, $80
        &[0xD3, 0xBF],               // 0b6 out [$bf], a   ; the console's own picture mode
        &[0x3E, 0x40],               // 0b8 ld a, $40
        &[0xD3, 0xBF],               // 0ba out [$bf], a
        &[0x3E, 0x81],               // 0bc ld a, $81
        &[0xD3, 0xBF],               // 0be out [$bf], a   ; screen on, all of tile 0
        &[0x18, 0xFE],               // 0c0 spin: jr spin
    ]
    .concat();
    sega_8_bit_rom(&RETURN, &program, console, Region::America)
}

/// A Master System game. A colour is one byte, two bits each of blue, green and
/// red.
pub fn master_system() -> Game {
    const RED: u8 = 0x03;
    const GREEN: u8 = 0x0C;
    Game {
        file_name: "game.sms",
        rom: sega_8_bit_game(Sega8Bit::MasterSystem, [RED; 2], [GREEN; 2]),
        first: &[[0xFF, 0x00, 0x00]],
        again: &[[0x00, 0xFF, 0x00]],
        signature_at: |i| i,
    }
}

/// A Game Gear game. A colour is two bytes, four bits each of blue, green and
/// red.
pub fn game_gear() -> Game {
    const RED: u16 = 0x000F;
    const BLUE: u16 = 0x0F00;
    Game {
        file_name: "game.gg",
        rom: sega_8_bit_game(Sega8Bit::GameGear, RED.to_le_bytes(), BLUE.to_le_bytes()),
        first: &[[0xFF, 0x00, 0x00]],
        again: &[[0x00, 0x00, 0xFF]],
        signature_at: |i| i,
    }
}
