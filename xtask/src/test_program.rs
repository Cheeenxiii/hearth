//! `cargo xtask test-program`: builds the native test game of `tests/program/`, and writes the
//! USB drive that installs it: its recipe, what the recipe downloads, and the player's file.

use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

use crate::shell_screens::build_dir;
use crate::{recreate_dir, repo_root, run_command};

const SOURCES: &str = "tests/program";
const OUTPUT_DIR: &str = "out/program";
const PROGRAM: &str = "hearth-test-program";
/// The id of the recipe, which names its directory.
const ID: &str = "test-program";
const PLAYERS_FILE: &str = "original.dat";

pub fn run() -> Result<()> {
    let root = repo_root();
    let sources = root.join(SOURCES);
    let output = root.join(OUTPUT_DIR);
    let drive = output.join("drive");
    recreate_dir(&output)?;
    fs::create_dir(&drive)?;

    cargo(&["build", "--package", PROGRAM])?;
    let program = build_dir(&root).join(PROGRAM);
    let archive = drive.join(format!("{PROGRAM}.tar.gz"));
    run_command(
        Command::new("tar")
            .args(["--create", "--gzip", "--file"])
            .arg(&archive)
            .arg("--directory")
            .arg(build_dir(&root))
            .arg(PROGRAM),
    )?;

    let recipe = output.join(ID);
    fs::create_dir(&recipe)?;
    write_recipe(&sources.join("recipe.toml"), &recipe, &program, &archive)?;
    cargo(&[
        "run",
        "--package",
        "hearth-recipe-tool",
        "--",
        "pack",
        "--output",
        path(&drive)?,
        path(&recipe)?,
    ])?;
    fs::copy(sources.join(PLAYERS_FILE), drive.join(PLAYERS_FILE))?;
    println!("USB drive of the test program: {}", drive.display());
    Ok(())
}

/// Writes the recipe into `directory`, with the download that `archive`, which holds `program`,
/// stands for.
fn write_recipe(source: &Path, directory: &Path, program: &Path, archive: &Path) -> Result<()> {
    let content = fs::read(archive)?;
    let digest = Sha256::digest(&content);
    let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    let mut recipe =
        fs::read(source).with_context(|| format!("failed to read {}", source.display()))?;
    write!(
        recipe,
        r#"
[[download]]
url = "https://example.org/{PROGRAM}.tar.gz"
size = {}
sha256 = "{digest}"
kind = "tar"
unpacked = {}
"#,
        content.len(),
        fs::metadata(program)?.len()
    )?;
    fs::write(directory.join("recipe.toml"), recipe)?;
    Ok(())
}

fn cargo(arguments: &[&str]) -> Result<()> {
    run_command(
        Command::new(env!("CARGO"))
            .current_dir(repo_root())
            .args([arguments[0], "--locked"])
            .args(&arguments[1..]),
    )
}

fn path(path: &Path) -> Result<&str> {
    path.to_str()
        .context("the repository is not at a UTF-8 path")
}
