//! Developer tasks for the Hearth repository, run as `cargo xtask <command>`.

mod arch;
mod boot_key;
mod cores;
mod cover;
mod disk;
mod family;
mod image;
mod installer;
mod licenses;
mod machines;
mod parts;
mod release;
mod self_test;
mod shell_screens;
mod test_rom;
mod test_windows_game;
mod text_entry;
mod translations;
mod update;
mod vm;

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(about = "Hearth developer tasks")]
struct Cli {
    #[command(subcommand)]
    command: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Check and build the libretro cores.
    Cores(cores::Args),
    /// Check and build the libraries of Hearth's engines.
    Libraries(cores::libraries::Args),
    /// Build the bootable disk image with mkosi.
    Image(image::Args),
    /// Build a version of the system as an update for a USB drive.
    Update(update::Args),
    /// Make the installation medium from the disk image.
    Installer(installer::Args),
    /// Make the image to write to a card for a machine of a family (ADR 0069).
    Card(family::CardArgs),
    /// Prepare the files of a release, and sign them.
    Release(release::Args),
    /// Make the drive that tests a machine from the disk image.
    SelfTest(self_test::Args),
    /// Check the licences of the crates in the image, and install their notices.
    Licenses(licenses::Args),
    /// List the ARM machines that the image has the drivers for, and the modules they start with.
    Machines(machines::Args),
    /// List, check and watch the parts that Hearth is made of.
    Parts(parts::Args),
    /// Build the Game Boy Advance test ROM.
    TestRom,
    /// Build the Windows test game.
    TestWindowsGame,
    /// Boot the disk image in QEMU and check that a scenario passes.
    Vm(vm::Args),
    /// Capture the shell under the headless compositor at several output
    /// sizes and check home's layout.
    ShellScreens(shell_screens::Args),
    /// Type on the on-screen keyboard under the headless compositor, by
    /// touch and by controller, and measure its latency.
    TextEntry(text_entry::Args),
    /// Extract the strings of the interface, and check its translations.
    Translations(translations::Args),
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Task::Cores(args) => cores::run(&args),
        Task::Libraries(args) => cores::libraries::run(&args),
        Task::Image(args) => image::run(&args),
        Task::Update(args) => update::run(&args),
        Task::Installer(args) => installer::run(&args),
        Task::Card(args) => family::card(&args),
        Task::Release(args) => release::run(&args),
        Task::SelfTest(args) => self_test::run(&args),
        Task::Licenses(args) => licenses::run(&args),
        Task::Machines(args) => machines::run(&args),
        Task::Parts(args) => parts::run(&args),
        Task::TestRom => test_rom::run(),
        Task::TestWindowsGame => test_windows_game::run(),
        Task::Vm(args) => vm::run(&args),
        Task::ShellScreens(args) => shell_screens::run(&args),
        Task::TextEntry(args) => text_entry::run(&args),
        Task::Translations(args) => translations::run(&args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

/// Root of the repository.
fn repo_root() -> PathBuf {
    // Cargo sets CARGO_MANIFEST_DIR to the absolute path of xtask/, which sits at the root.
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root
}

/// Runs a command to completion with inherited stdio and fails on a non-zero exit status.
fn run_command(command: &mut Command) -> Result<()> {
    let program = command.get_program().to_string_lossy().into_owned();
    let status = command.status().map_err(|err| spawn_error(&program, err))?;
    if !status.success() {
        bail!("`{program}` failed with {status}");
    }
    Ok(())
}

/// Turns a spawn failure into an error that names the missing program.
fn spawn_error(program: &str, err: io::Error) -> anyhow::Error {
    if err.kind() == io::ErrorKind::NotFound {
        anyhow::anyhow!("`{program}` was not found in PATH")
    } else {
        anyhow::Error::new(err).context(format!("failed to start `{program}`"))
    }
}

/// Removes `dir` if it exists and creates it again, empty.
fn recreate_dir(dir: &Path) -> Result<()> {
    if dir.exists() {
        std::fs::remove_dir_all(dir)
            .with_context(|| format!("failed to remove {}", dir.display()))?;
    }
    std::fs::create_dir_all(dir).with_context(|| format!("failed to create {}", dir.display()))
}
