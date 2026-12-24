//! `cargo xtask test-windows-game`: builds the Windows test game from
//! `tests/windows/` with the `x86_64-w64-mingw32` toolchain.

use std::fs;
use std::process::Command;

use anyhow::{Context, Result};

use crate::{repo_root, run_command};

const SOURCE: &str = "tests/windows/game.c";
const OUTPUT: &str = "out/windows/hearth-test.exe";

pub fn run() -> Result<()> {
    let root = repo_root();
    let output = root.join(OUTPUT);
    if let Some(directory) = output.parent() {
        fs::create_dir_all(directory)
            .with_context(|| format!("failed to create {}", directory.display()))?;
    }
    run_command(
        Command::new("x86_64-w64-mingw32-gcc")
            .args([
                "-municode",
                "-mwindows",
                "-O2",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-o",
            ])
            .arg(&output)
            .arg(root.join(SOURCE))
            .args([
                "-ld3d11",
                "-ld3dcompiler",
                "-ldxguid",
                "-lws2_32",
                "-lwinmm",
                "-lxinput1_4",
            ]),
    )?;
    println!("Windows test game: {}", output.display());
    Ok(())
}
