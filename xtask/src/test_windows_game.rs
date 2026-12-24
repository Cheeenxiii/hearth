//! `cargo xtask test-windows-game`: builds the Windows test game and its
//! installer from `tests/windows/`, with the `x86_64-w64-mingw32` toolchain
//! and msitools.

use std::fs;
use std::process::Command;

use anyhow::{Context, Result};

use crate::{repo_root, run_command};

const SOURCES: &str = "tests/windows";
const OUTPUT_DIR: &str = "out/windows";

pub fn run() -> Result<()> {
    let sources = repo_root().join(SOURCES);
    let output = repo_root().join(OUTPUT_DIR);
    fs::create_dir_all(&output)
        .with_context(|| format!("failed to create {}", output.display()))?;
    let program = output.join("hearth-test.exe");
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
            .arg(&program)
            .arg(sources.join("game.c"))
            .args([
                "-ld3d11",
                "-ld3dcompiler",
                "-ldxguid",
                "-lws2_32",
                "-lwinmm",
                "-lxinput1_4",
            ]),
    )?;
    println!("Windows test game: {}", program.display());

    let installer = output.join("Hearth Test Setup.msi");
    run_command(
        Command::new("wixl")
            .args(["--arch", "x64"])
            .arg("-D")
            .arg(format!("program={}", program.display()))
            .arg("-D")
            .arg(format!("data={}", sources.join("README.md").display()))
            .arg("--output")
            .arg(&installer)
            .arg(sources.join("game.wxs")),
    )?;
    println!("Its installer: {}", installer.display());
    Ok(())
}
