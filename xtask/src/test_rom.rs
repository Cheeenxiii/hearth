//! `cargo xtask test-rom`: builds the Game Boy Advance test ROM from
//! `tests/roms/hearth-test/` with the `arm-none-eabi` toolchain.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::{repo_root, run_command};

const SOURCE_DIR: &str = "tests/roms/hearth-test";
const OUTPUT_DIR: &str = "out/roms";
const NAME: &str = "hearth-test";

/// Range of the cartridge header covered by its checksum, and the checksum's offset.
const HEADER_CHECKED: std::ops::Range<usize> = 0xA0..0xBD;
const HEADER_CHECKSUM: usize = 0xBD;

#[derive(clap::Args)]
pub struct Args {
    /// Path of the ROM to write [default: out/roms/hearth-test.gba].
    #[arg(long, value_name = "FILE")]
    output: Option<PathBuf>,
}

pub fn run(args: &Args) -> Result<()> {
    let root = repo_root();
    let source = root.join(SOURCE_DIR);
    let build_dir = root.join(OUTPUT_DIR);
    fs::create_dir_all(&build_dir)
        .with_context(|| format!("failed to create {}", build_dir.display()))?;
    let elf = build_dir.join(format!("{NAME}.elf"));
    let rom = args
        .output
        .clone()
        .unwrap_or_else(|| build_dir.join(format!("{NAME}.gba")));

    run_command(
        Command::new("arm-none-eabi-gcc")
            .args([
                "-mcpu=arm7tdmi",
                "-mthumb",
                "-mthumb-interwork",
                "-O2",
                "-ffreestanding",
                "-fno-tree-loop-distribute-patterns",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-nostdlib",
                "-T",
            ])
            .arg(source.join("gba.ld"))
            .arg("-o")
            .arg(&elf)
            .arg(source.join("crt0.s"))
            .arg(source.join("main.c"))
            .arg("-lgcc"),
    )?;
    run_command(
        Command::new("arm-none-eabi-objcopy")
            .args(["-O", "binary"])
            .arg(&elf)
            .arg(&rom),
    )?;
    seal_header(&rom)?;
    println!("test ROM: {}", rom.display());
    Ok(())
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
