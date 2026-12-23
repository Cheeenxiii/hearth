//! What only the Game Boy has: cartridges with a clock, which runs on while the
//! console is off, and a boot ROM that shows a logo.

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, ensure};

use crate::games::{self, GameBoy, GameBoyBoard};
use crate::libretro::Memory;
use crate::machine::Machine;
use crate::{SAMEBOY, SAMEBOY_COLOR, SERIAL};

/// Frames for a Game Boy to show the cartridge's logo and start the game.
const START_FRAMES: usize = 180;

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

fn now() -> anyhow::Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}

/// Runs a game whose clock was `saved`, and returns its battery RAM and the
/// clock the host would save.
fn run_with_clock(rom: Vec<u8>, saved: &[u8]) -> anyhow::Result<(Vec<u8>, Vec<u8>)> {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut machine = Machine::load(SAMEBOY.name, "game.gb", rom, Vec::new())?;
    let clock = machine
        .core
        .memory_mut(Memory::Rtc)
        .context("the core exposes no clock")?;
    ensure!(
        clock.len() == saved.len(),
        "a clock of {} bytes, not {}",
        clock.len(),
        saved.len()
    );
    clock.copy_from_slice(saved);
    machine.run(START_FRAMES)?;
    let memory = |memory| machine.core.memory(memory).map(<[u8]>::to_vec);
    Ok((
        memory(Memory::SaveRam).context("the game has no battery RAM")?,
        memory(Memory::Rtc).context("the clock is gone")?,
    ))
}

/// The clock of an MBC3 cartridge as emulators save it: seconds, minutes, hours
/// and days, the same as the game last read them, and the time of the save.
fn mbc3_clock([days, hours, minutes, seconds]: [u32; 4], saved_at: u64) -> Vec<u8> {
    let registers = [seconds, minutes, hours, days, 0];
    let mut clock: Vec<u8> = [registers, registers]
        .concat()
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    clock.extend(saved_at.to_le_bytes());
    clock
}

#[test]
fn the_clock_of_a_cartridge_runs_while_the_console_is_off() -> anyhow::Result<()> {
    let saved = mbc3_clock([1, 2, 3, 4], now()? - DAY - HOUR);
    let (ram, clock) = run_with_clock(mbc3_game(), &saved)?;
    ensure!(
        ram[1..4] == [3, 3, 2],
        "the game reads {} days, {}:{:02}, not 2 days, 3:03",
        ram[3],
        ram[2],
        ram[1]
    );
    let registers: Vec<u8> = clock[4..16].iter().step_by(4).copied().collect();
    ensure!(registers == [3, 3, 2], "the clock to save is {clock:?}");
    let saved_at = u64::from_le_bytes(clock[40..].try_into()?);
    ensure!(now()?.abs_diff(saved_at) < MINUTE, "saved at {saved_at}");
    Ok(())
}

/// The clock of a HuC3 cartridge as SameBoy saves it: the time of the save, the
/// minutes and days, and an alarm that is off.
fn huc3_clock(days: u16, minutes: u16, saved_at: u64) -> Vec<u8> {
    let mut clock = saved_at.to_le_bytes().to_vec();
    for value in [minutes, days, 0, 0] {
        clock.extend(value.to_le_bytes());
    }
    clock.push(0);
    clock
}

/// The days and minutes that the HuC3 game read, one digit in a byte.
fn huc3_time(ram: &[u8]) -> (u16, u16) {
    let read = |digits: &[u8]| {
        digits
            .iter()
            .rev()
            .fold(0, |value, &digit| value << 4 | u16::from(digit))
    };
    (read(&ram[3..7]), read(&ram[0..3]))
}

#[test]
fn the_clock_of_a_huc3_cartridge_runs_while_the_console_is_off() -> anyhow::Result<()> {
    let (ram, clock) = run_with_clock(huc3_game(), &huc3_clock(5, 100, now()? - DAY - HOUR))?;
    let (days, minutes) = huc3_time(&ram);
    // A minute may end during the test.
    ensure!(
        days == 6 && (160..=161).contains(&minutes),
        "the game reads {days} days and {minutes} minutes, not 6 and 160"
    );
    ensure!(
        clock[8..] == huc3_clock(days, minutes, 0)[8..],
        "the clock to save is {clock:?}"
    );
    Ok(())
}

/// The player sets the console's clock by hand, and may set it back.
#[test]
fn the_clock_of_a_cartridge_outlives_a_console_set_back() -> anyhow::Result<()> {
    let saved_at = now()? + DAY;

    let (ram, clock) = run_with_clock(mbc3_game(), &mbc3_clock([1, 2, 3, 4], saved_at))?;
    ensure!(
        ram[1..4] == [3, 2, 1],
        "the MBC3 game reads {:?}",
        &ram[..4]
    );
    ensure!(
        clock[16] == 0,
        "the MBC3 clock is marked {:#04x}",
        clock[16]
    );

    let (ram, clock) = run_with_clock(huc3_game(), &huc3_clock(5, 100, saved_at))?;
    let (days, minutes) = huc3_time(&ram);
    ensure!(
        days == 5 && (100..=101).contains(&minutes),
        "the HuC3 game reads {days} days and {minutes} minutes"
    );
    let saved_at = u64::from_le_bytes(clock[..8].try_into()?);
    ensure!(
        now()?.abs_diff(saved_at) < 2 * MINUTE,
        "saved at {saved_at}"
    );
    Ok(())
}

/// The boot ROM of the Game Boy Color shows the logo of its author, which the
/// player must not see.
#[test]
fn a_game_boy_color_game_starts_at_once() -> anyhow::Result<()> {
    const FRAMES: usize = 5;
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let game = games::game_boy_color();
    let mut machine = Machine::load(
        SAMEBOY_COLOR.name,
        game.file_name,
        game.rom.clone(),
        Vec::new(),
    )?;
    machine.run(FRAMES)?;
    let ram = machine
        .core
        .memory(Memory::SaveRam)
        .context("the game has no battery RAM")?;
    ensure!(game.is_saved(ram), "not started after {FRAMES} frames");
    Ok(())
}

/// Copies the clock's registers, latched, to the battery RAM: seconds, minutes,
/// hours, days.
fn mbc3_game() -> Vec<u8> {
    let copy = |register: u8, to: u8| {
        [
            &[0x3E, register][..], // ld a, register
            &[0xEA, 0x00, 0x40],   // ld [$4000], a
            &[0xFA, 0x00, 0xA0],   // ld a, [$a000]
            &[0x47],               // ld b, a
            &[0xAF],               // xor a
            &[0xEA, 0x00, 0x40],   // ld [$4000], a  ; the battery RAM
            &[0x78],               // ld a, b
            &[0xEA, to, 0xA0],     // ld [$a000+to], a
        ]
        .concat()
    };
    repeat(
        &[
            &[0xAF][..],         // xor a
            &[0xEA, 0x00, 0x60], // ld [$6000], a
            &[0x3C],             // inc a
            &[0xEA, 0x00, 0x60], // ld [$6000], a  ; latch the clock
            &copy(0x08, 0),
            &copy(0x09, 1),
            &copy(0x0A, 2),
            &copy(0x0B, 3),
        ]
        .concat(),
        GameBoyBoard::Mbc3Clock,
    )
}

/// Copies the digits of the clock, in base 16 from the lowest, to the battery
/// RAM: three of the minutes, then four of the days.
fn huc3_game() -> Vec<u8> {
    let mode = |mode: u8| [0x3E, mode, 0xEA, 0x00, 0x00]; // ld a, mode; ld [$0000], a
    let command = |command: u8| {
        [
            &mode(0x0B)[..],
            &[0x3E, command],    // ld a, command
            &[0xEA, 0x00, 0xA0], // ld [$a000], a
        ]
        .concat()
    };
    let copy = |to: u8| {
        [
            &command(0x10)[..], // read a digit, and go to the next
            &mode(0x0C),
            &[0xFA, 0x00, 0xA0], // ld a, [$a000]
            &[0xE6, 0x0F],       // and $0f
            &[0x47],             // ld b, a
            &mode(0x0A),         // the battery RAM
            &[0x78],             // ld a, b
            &[0xEA, to, 0xA0],   // ld [$a000+to], a
        ]
        .concat()
    };
    let digits: Vec<u8> = (0..7).flat_map(copy).collect();
    // From the first digit.
    repeat(
        &[command(0x40), command(0x50), digits].concat(),
        GameBoyBoard::Huc3,
    )
}

/// A game that runs `program` again and again, with the battery RAM on.
fn repeat(program: &[u8], board: GameBoyBoard) -> Vec<u8> {
    const LOOP: u16 = 0x0156;
    let [loop_lo, loop_hi] = LOOP.to_le_bytes();
    let program = [
        &[0xF3][..],               // 150 di
        &[0x3E, 0x0A],             // 151 ld a, $0a
        &[0xEA, 0x00, 0x00],       // 153 ld [$0000], a
        program,                   // 156 loop:
        &[0xC3, loop_lo, loop_hi], // jp loop
    ]
    .concat();
    games::game_boy_rom(&program, GameBoy::Original, board)
}
