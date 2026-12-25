//! `cargo xtask test-windows-game`: builds the Windows test game and its
//! installers from `tests/windows/`, with the `x86_64-w64-mingw32` toolchain
//! and msitools.

use std::fs;
use std::path::Path;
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
    compile(
        &sources.join("game.c"),
        &program,
        &[
            "-ld3d11",
            "-ld3dcompiler",
            "-ldxguid",
            "-lws2_32",
            "-lwinmm",
            "-lxinput1_4",
        ],
    )?;
    println!("Windows test game: {}", program.display());

    let installer = output.join("Hearth Test Setup.msi");
    package(
        &sources.join("game.wxs"),
        &installer,
        &[("program", &program), ("data", &sources.join("README.md"))],
    )?;
    println!("Its installer: {}", installer.display());

    let patch = output.join("Hearth Test Patch.msi");
    package(
        &sources.join("patch.wxs"),
        &patch,
        &[("data", &sources.join("README.md"))],
    )?;
    println!("Its patch: {}", patch.display());

    let question = output.join("question.dll");
    compile(
        &sources.join("question.c"),
        &question,
        &["-shared", "-lgdi32"],
    )?;
    let asking = output.join("Hearth Asking Setup.msi");
    package(
        &sources.join("asking.wxs"),
        &asking,
        &[("program", &program), ("question", &question)],
    )?;
    println!("Its installer that asks a question: {}", asking.display());
    Ok(())
}

fn compile(source: &Path, program: &Path, options: &[&str]) -> Result<()> {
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
            .arg(program)
            .arg(source)
            .args(options),
    )
}

fn package(source: &Path, installer: &Path, files: &[(&str, &Path)]) -> Result<()> {
    let mut wixl = Command::new("wixl");
    wixl.args(["--arch", "x64"]);
    for (variable, file) in files {
        wixl.arg("-D").arg(format!("{variable}={}", file.display()));
    }
    run_command(wixl.arg("--output").arg(installer).arg(source))
}
