//! The cartridges that keep a save elsewhere than in plain battery RAM: each
//! core run in this process with a game for the cartridge's board. The game
//! adds one to a byte of each memory the board backs with a battery, so the
//! test sees both that the game finds what the host restored and that the host
//! gets what the game saved.

use anyhow::{Context as _, ensure};
use hearth_test_sega_8_bit::System;

use crate::games::{self, Region};
use crate::libretro::Memory;
use crate::machine::Machine;
use crate::{Core, GEARSYSTEM_GAME_GEAR, MESEN, MESEN_S, SERIAL};

/// Frames for the game to start and save.
const FRAMES: usize = 30;

/// What the memories hold before the game starts, and once it has saved.
const RESTORED: u8 = 0x5A;
const SAVED: u8 = RESTORED + 1;

/// The game `rom` changes the byte at each of `offsets` of the save memory the
/// core exposes.
fn check(core: &Core, file_name: &str, rom: Vec<u8>, offsets: &[usize]) -> anyhow::Result<()> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut machine = Machine::load(core.name, file_name, rom, Vec::new())?;
    let memory = machine
        .core
        .memory_mut(Memory::SaveRam)
        .context("the core exposes no save memory")?;
    for &offset in offsets {
        *memory
            .get_mut(offset)
            .with_context(|| format!("no byte {offset:#x}"))? = RESTORED;
    }
    machine.run(FRAMES)?;
    let memory = machine
        .core
        .memory(Memory::SaveRam)
        .context("the save memory is gone")?;
    for &offset in offsets {
        ensure!(
            memory[offset] == SAVED,
            "the byte at {offset:#x} is {:#x}, not {SAVED:#x}",
            memory[offset]
        );
    }
    Ok(())
}

#[test]
fn a_super_fx_game_is_saved() -> anyhow::Result<()> {
    let mut rom = snes_rom(0x70_0000);
    rom[0x7FBD] = 0x05; // 32 KiB of RAM on the Super FX
    rom[0x7FD6] = 0x15; // ROM, Super FX, RAM and battery
    check(&MESEN_S, "game.sfc", rom, &[0])
}

#[test]
fn a_game_saved_in_the_internal_ram_of_the_sa_1_is_saved() -> anyhow::Result<()> {
    let mut rom = snes_rom(0x00_3000);
    rom[0x7FD5] = 0x23; // SA-1 memory map
    rom[0x7FD6] = 0x35; // ROM, SA-1, RAM and battery
    check(&MESEN_S, "game.sfc", rom, &[0])
}

/// Most SA-1 games save in the RAM of the cartridge, which the chip shares.
#[test]
fn a_game_saved_in_the_cartridge_ram_of_the_sa_1_is_saved() -> anyhow::Result<()> {
    let mut rom = snes_rom(0x40_0000);
    rom[0x7FD5] = 0x23; // SA-1 memory map
    rom[0x7FD6] = 0x35; // ROM, SA-1, RAM and battery
    rom[0x7FD8] = 0x03; // 8 KiB of RAM
    check(&MESEN_S, "game.sfc", rom, &[0])
}

/// The board has battery RAM too, and the core's save memory has both, in the
/// order Mesen keeps them in a file.
#[test]
fn a_game_saved_in_the_namco_163_is_saved() -> anyhow::Result<()> {
    const AT: u8 = 0x40;
    let program = [
        &[0xA9, 0x40 | AT][..], // lda #$40     ; battery RAM writable, sound RAM address
        &[0x8D, 0x00, 0xF8],    // sta $f800
        &[0xAD, 0x00, 0x48],    // lda $4800    ; the sound RAM
        &ADD_ONE,
        &[0x8D, 0x00, 0x48], // sta $4800
        &[0xAD, 0x00, 0x60], // lda $6000    ; the battery RAM
        &ADD_ONE,
        &[0x8D, 0x00, 0x60], // sta $6000
    ]
    .concat();
    check(
        &MESEN,
        "game.nes",
        nes_rom(19, &program),
        &[0, 0x2000 + usize::from(AT)],
    )
}

/// The Taito X1-017 has RAM of its own, saved even when the file's header lacks
/// the battery flag.
#[test]
fn a_game_saved_in_the_taito_x1_017_is_saved() -> anyhow::Result<()> {
    let program = [
        &[0xA9, 0xCA][..],   // lda #$ca
        &[0x8D, 0xF7, 0x7E], // sta $7ef7    ; the RAM on
        &[0xAD, 0x00, 0x60], // lda $6000
        &ADD_ONE,
        &[0x8D, 0x00, 0x60], // sta $6000
    ]
    .concat();
    let mut rom = nes_rom(82, &program);
    rom[6] &= !0x02; // no battery flag
    check(&MESEN, "game.nes", rom, &[0])
}

/// The Racermate board keeps its save in the memory of its tiles.
#[test]
fn a_game_saved_in_tile_memory_is_saved() -> anyhow::Result<()> {
    let address = [
        &[0xA9, 0x00][..],   // lda #$00
        &[0x8D, 0x06, 0x20], // sta $2006
        &[0x8D, 0x06, 0x20], // sta $2006    ; PPU address $0000
    ]
    .concat();
    let program = [
        &[0x2C, 0x02, 0x20][..], // wait1: bit $2002
        &[0x10, 0xFB],           // bpl wait1    ; the PPU warms up
        &[0x2C, 0x02, 0x20],     // wait2: bit $2002
        &[0x10, 0xFB],           // bpl wait2    ; for two vblanks
        &address,
        &[0xAD, 0x07, 0x20], // lda $2007    ; reads come one late
        &[0xAD, 0x07, 0x20], // lda $2007
        &ADD_ONE,
        &[0xAA], // tax
        &address,
        &[0x8E, 0x07, 0x20], // stx $2007
    ]
    .concat();
    let mut rom = nes_rom(168, &program);
    rom[5] = 0; // no tiles in ROM
    check(&MESEN, "game.nes", rom, &[0])
}

/// The game talks to the board's 256-byte EEPROM as to the chip, one bit of
/// its two-wire bus at a time.
#[test]
fn a_game_saved_in_an_eeprom_is_saved() -> anyhow::Result<()> {
    const AT: u8 = 0x07;
    const CLOCK: u8 = 0x20;
    const DATA: u8 = 0x40;
    let bus = |lines: u8| [0xA9, lines, 0x8D, 0x0D, 0x80]; // lda #lines; sta $800d
    let start = [bus(DATA), bus(CLOCK | DATA), bus(CLOCK), bus(0)].concat();
    let stop = [bus(0), bus(CLOCK), bus(CLOCK | DATA)].concat();
    // The ninth clock of a byte, where the receiver answers.
    let answer = [bus(DATA), bus(CLOCK | DATA), bus(DATA)].concat();
    let send = |byte: u8| {
        let mut code = Vec::new();
        for bit in (0..8).rev() {
            let data = if byte >> bit & 1 == 1 { DATA } else { 0 };
            code.extend([bus(data), bus(CLOCK | data), bus(data)].concat());
        }
        code.extend(&answer);
        code
    };
    // Shifts one bit of the bus into $00.
    let receive_bit = [
        &bus(DATA)[..],
        &bus(CLOCK | DATA),
        &[0xAD, 0x00, 0x60], // lda $6000    ; bit 4: the data line
        &[0x29, 0x10],       // and #$10
        &[0xC9, 0x10],       // cmp #$10
        &[0x26, 0x00],       // rol $00
    ]
    .concat();
    // Shifts one bit of $00 out to the bus.
    let send_bit = [
        &[0x06, 0x00][..],   // asl $00
        &[0xA9, 0x00],       // lda #$00
        &[0x6A],             // ror a
        &[0x4A],             // lsr a         ; the bit on the data line
        &[0x8D, 0x0D, 0x80], // sta $800d
        &[0x09, CLOCK],      // ora #CLOCK
        &[0x8D, 0x0D, 0x80], // sta $800d
        &[0x29, DATA],       // and #DATA
        &[0x8D, 0x0D, 0x80], // sta $800d
    ]
    .concat();
    let program = [
        &start[..],
        &send(0xA0), // write to the chip
        &send(AT),   // from this address
        &start,
        &send(0xA1), // read from it
        &receive_bit.repeat(8),
        &answer,
        &stop,
        &[0xE6, 0x00], // inc $00
        &start,
        &send(0xA0),
        &send(AT),
        &send_bit.repeat(8),
        &answer,
        &stop,
    ]
    .concat();
    // The header's battery flag adds 8 KiB of battery RAM, before the EEPROM.
    check(
        &MESEN,
        "game.nes",
        nes_rom(16, &program),
        &[0x2000 + usize::from(AT)],
    )
}

/// The game talks to the 93C46 EEPROM of its cartridge as to the chip, one bit
/// at a time: a write that the chip must refuse, a read, then a write once the
/// chip allows it.
#[test]
fn a_game_gear_game_saved_in_an_eeprom_is_saved() -> anyhow::Result<()> {
    /// The CRC-32 of "World Series Baseball '95", whose cartridge has the chip.
    const WITH_EEPROM: u32 = 0x578A_8A38;
    const AT: u16 = 0x07;
    const DATA: u8 = 0x01;
    const CLOCK: u8 = 0x02;
    const SELECT: u8 = 0x04;
    // Commands: a start bit, two bits of operation and six of address.
    const START: u16 = 1 << 8;
    const READ: u16 = START | 0b10 << 6 | AT;
    const WRITE: u16 = START | 0b01 << 6 | AT;
    const ALLOW_WRITES: u16 = START | 0b11 << 4;
    let bus = |lines: u8| [0x3E, lines, 0x32, 0x00, 0x80]; // ld a, lines; ld [$8000], a
    let bit = |data: u8| [bus(SELECT | data), bus(SELECT | CLOCK | data)].concat();
    let command = |command: u16| {
        (0..9)
            .rev()
            .flat_map(|i| bit(if command >> i & 1 == 1 { DATA } else { 0 }))
            .collect::<Vec<u8>>()
    };
    // Shifts one bit of the chip into hl.
    let receive_bit = [
        &bit(0)[..],
        &[0x3A, 0x00, 0x80], // ld a, [$8000]
        &[0x1F],             // rra
        &[0xED, 0x6A],       // adc hl, hl
    ]
    .concat();
    // Shifts one bit of hl out to the chip.
    let send_bit = [
        &[0x29][..],         // add hl, hl
        &[0x3E, 0x00],       // ld a, 0
        &[0x17],             // rla
        &[0xF6, SELECT],     // or SELECT
        &[0x32, 0x00, 0x80], // ld [$8000], a
        &[0xF6, CLOCK],      // or CLOCK
        &[0x32, 0x00, 0x80], // ld [$8000], a
    ]
    .concat();
    let program = [
        &[0x3E, 0x08][..],   // ld a, $08
        &[0x32, 0xFC, 0xFF], // ld [$fffc], a  ; the chip on
        &command(WRITE),
        &bit(0).repeat(16),
        &bus(0),
        &command(READ),
        &receive_bit.repeat(16),
        &bus(0),
        &[0x2C], // inc l
        &command(ALLOW_WRITES),
        &bus(0),
        &command(WRITE),
        &send_bit.repeat(16),
        &bus(0),
        &[0x18, 0xFE], // spin: jr spin
    ]
    .concat();
    let mut rom = games::sega_8_bit_rom(&[], &program, System::GameGear, Region::America);
    games::set_crc32(&mut rom, WITH_EEPROM);
    // The save memory has the low byte of a word first.
    check(
        &GEARSYSTEM_GAME_GEAR,
        "game.gg",
        rom,
        &[2 * usize::from(AT)],
    )
}

/// clc; adc #1
const ADD_ONE: [u8; 3] = [0x18, 0x69, 0x01];

/// A file for the board `mapper` whose program runs once, at $E000: the only
/// 8 KiB every board maps at start.
fn nes_rom(mapper: u8, program: &[u8]) -> Vec<u8> {
    let start = [0x78, 0xD8]; // sei; cld
    let spin = 0xE000 + (start.len() + program.len()) as u16;
    let [spin_lo, spin_hi] = spin.to_le_bytes();
    let mut bank = vec![0; 0x2000];
    bank.extend(start);
    bank.extend(program);
    bank.extend([0x4C, spin_lo, spin_hi]); // spin: jmp spin
    let mut rom = games::nes_rom(&bank, Region::America);
    rom[6] |= mapper << 4;
    rom[7] |= mapper & 0xF0;
    let vectors = 0x10 + 0x3FFA;
    rom[vectors..vectors + 6].copy_from_slice(&[0x00, 0xE0, 0x00, 0xE0, 0x00, 0xE0]);
    rom
}

/// A file without battery RAM of its own, whose program adds one to the byte
/// at `address`.
fn snes_rom(address: u32) -> Vec<u8> {
    let [low, high, bank, _] = address.to_le_bytes();
    let program = [
        &[0x78][..],              // sei
        &[0x18],                  // clc
        &[0xFB],                  // xce           ; native mode, 8-bit registers
        &[0xA9, 0xFF],            // lda #$ff
        &[0x8D, 0x29, 0x22],      // sta $2229     ; the SA-1's internal RAM writable
        &[0x8D, 0x26, 0x22],      // sta $2226     ; and the cartridge's RAM
        &[0xAF, low, high, bank], // lda address
        &[0x1A],                  // inc a
        &[0x8F, low, high, bank], // sta address
        &[0x80, 0xFE],            // spin: bra spin
    ]
    .concat();
    let mut rom = games::snes_rom(&program, Region::America);
    rom[0x7FD8] = 0; // no battery RAM
    rom
}
