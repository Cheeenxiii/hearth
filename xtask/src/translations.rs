//! `cargo xtask translations`: keeps the translation files of the shell
//! (ADR 0030).

use anyhow::Result;
use clap::Subcommand;

use crate::repo_root;

const SHELL: &str = "hearth-shell";

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    task: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Add the new strings to the translation files, to translate by hand,
    /// and drop those the interface no longer has.
    Update,
    /// Check that the files hold the strings of the interface, all translated.
    Check,
}

pub fn run(args: &Args) -> Result<()> {
    let shell = repo_root().join("crates").join(SHELL);
    match args.task {
        Task::Update => hearth_linguist::update(&shell, SHELL),
        Task::Check => hearth_linguist::check(&shell, SHELL),
    }
}
