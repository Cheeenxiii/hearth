//! `cargo xtask translations`: keeps the translation files of the shell and of
//! the recovery client (ADR 0030).

use anyhow::{Result, ensure};
use clap::Subcommand;

use crate::repo_root;

const SHELL: &str = "hearth-shell";
const RECOVERY: &str = "hearth-recovery";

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
    /// Check that the files hold the strings of the interface, all translated,
    /// and that both programs are in the same languages.
    Check,
}

pub fn run(args: &Args) -> Result<()> {
    let crates = repo_root().join("crates");
    let programs = [SHELL, RECOVERY];
    match args.task {
        Task::Update => programs
            .iter()
            .try_for_each(|name| hearth_linguist::update(&crates.join(name), name)),
        Task::Check => {
            for name in programs {
                hearth_linguist::check(&crates.join(name), name)?;
            }
            let [shell, recovery] =
                programs.map(|name| hearth_linguist::locales(&crates.join(name)));
            let (shell, recovery) = (shell?, recovery?);
            ensure!(
                shell == recovery,
                "{SHELL} is in {shell:?}, and {RECOVERY} in {recovery:?}"
            );
            Ok(())
        }
    }
}
