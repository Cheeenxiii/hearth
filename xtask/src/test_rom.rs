//! `cargo xtask test-rom`: builds the test ROMs of `tests/roms/` with the `arm-none-eabi`
//! toolchain, and writes the discs of the PlayStation test game.

use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use hearth_test_ps1::two_discs;

use crate::{repo_root, run_command};

const SOURCE_DIR: &str = "tests/roms";
const OUTPUT_DIR: &str = "out/roms";

/// Options of every program: Thumb code that needs no C library.
const PROGRAM: [&str; 8] = [
    "-mthumb",
    "-mthumb-interwork",
    "-O2",
    "-ffreestanding",
    "-fno-tree-loop-distribute-patterns",
    "-Wall",
    "-Wextra",
    "-Werror",
];

/// The processors of the consoles: that of the Game Boy Advance, which is also the second
/// one of the DS, and the main one of the DS.
const ARM7: &str = "-mcpu=arm7tdmi";
const ARM9: &str = "-mcpu=arm946e-s";

/// Range of the cartridge header covered by its checksum, and the checksum's offset.
const HEADER_CHECKED: std::ops::Range<usize> = 0xA0..0xBD;
const HEADER_CHECKSUM: usize = 0xBD;

pub fn run() -> Result<()> {
    let root = repo_root();
    let sources = root.join(SOURCE_DIR);
    let build_dir = root.join(OUTPUT_DIR);
    fs::create_dir_all(&build_dir)
        .with_context(|| format!("failed to create {}", build_dir.display()))?;
    build_one_screen(&sources.join("hearth-test"), &build_dir)?;
    build_two_screens(&sources.join("two-screens"), &build_dir)?;
    write_discs(&build_dir)
}

/// Writes the discs of the PlayStation game, each under a name that tells its number, by which
/// the import finds the discs of one game.
fn write_discs(build_dir: &Path) -> Result<()> {
    for (number, disc) in (1..).zip(two_discs::discs()?) {
        let path = build_dir.join(format!("two-discs (Disc {number}).chd"));
        fs::write(&path, disc.chd())
            .with_context(|| format!("failed to write {}", path.display()))?;
        println!("test disc: {}", path.display());
    }
    Ok(())
}

/// Builds the Game Boy Advance ROM.
fn build_one_screen(source: &Path, build_dir: &Path) -> Result<()> {
    let elf = build_dir.join("hearth-test.elf");
    let rom = build_dir.join("hearth-test.gba");
    run_command(
        gcc(ARM7)
            .args(["-nostdlib", "-T"])
            .arg(source.join("gba.ld"))
            .arg("-o")
            .arg(&elf)
            .arg(source.join("crt0.s"))
            .arg(source.join("main.c"))
            .arg("-lgcc"),
    )?;
    extract(&elf, &rom)?;
    seal_header(&rom)?;
    println!("test ROM: {}", rom.display());
    Ok(())
}

/// Builds the DS ROM, which holds a program for each processor.
fn build_two_screens(source: &Path, build_dir: &Path) -> Result<()> {
    let elf = build_dir.join("two-screens.elf");
    let rom = build_dir.join("two-screens.nds");
    let mut link = gcc(ARM9);
    link.args(["-nostdlib", "-T"])
        .arg(source.join("nds.ld"))
        .arg("-o")
        .arg(&elf);
    // The linker script tells the programs apart by the names of their objects.
    for (file, cpu, object) in [
        ("crt0.s", ARM9, "crt0.o"),
        ("arm9.c", ARM9, "arm9.o"),
        ("arm7.c", ARM7, "arm7.o"),
    ] {
        let object = build_dir.join(object);
        run_command(
            gcc(cpu)
                .arg("-c")
                .arg(source.join(file))
                .arg("-o")
                .arg(&object),
        )?;
        link.arg(object);
    }
    run_command(&mut link)?;
    extract(&elf, &rom)?;
    println!("test ROM: {}", rom.display());
    Ok(())
}

fn gcc(cpu: &str) -> Command {
    let mut command = Command::new("arm-none-eabi-gcc");
    command.arg(cpu).args(PROGRAM);
    command
}

/// Writes what the cartridge holds of the program `elf` to `rom`.
fn extract(elf: &Path, rom: &Path) -> Result<()> {
    run_command(
        Command::new("arm-none-eabi-objcopy")
            .args(["-O", "binary"])
            .arg(elf)
            .arg(rom),
    )
}

/// Writes the cartridge header checksum into the ROM at `path`.
fn seal_header(path: &Path) -> Result<()> {
    let mut rom = fs::read(path).with_context(|| format!("failed to read {}", path.display()))?;
    if rom.len() <= HEADER_CHECKSUM {
        bail!("{} is too short for a cartridge header", path.display());
    }
    rom[HEADER_CHECKSUM] = header_checksum(&rom[HEADER_CHECKED]);
    fs::write(path, rom).with_context(|| format!("failed to write {}", path.display()))
}

/// The complement check of a Game Boy Advance cartridge header.
fn header_checksum(header: &[u8]) -> u8 {
    header
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_sub(*byte))
        .wrapping_sub(0x19)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_checksum_complements_the_header() {
        assert_eq!(header_checksum(&[0; 29]), 0xE7);
        let header: Vec<u8> = (0..29).collect();
        let sum = header.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte));
        assert_eq!(
            sum.wrapping_add(header_checksum(&header))
                .wrapping_add(0x19),
            0
        );
    }
}
