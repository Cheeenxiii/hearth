//! `cargo xtask translations`: keeps the translation files of the programs that
//! draw the interface (ADR 0030).

use anyhow::{Result, ensure};
use clap::Subcommand;

use crate::repo_root;

const SHELL: &str = "hearth-shell";
/// Those that take the shell's place.
const OTHERS: [&str; 2] = ["hearth-recovery", "hearth-self-test"];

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
    /// and that every program is in the same languages.
    Check,
}

pub fn run(args: &Args) -> Result<()> {
    let crates = repo_root().join("crates");
    let programs = || std::iter::once(SHELL).chain(OTHERS);
    match args.task {
        Task::Update => {
            programs().try_for_each(|name| hearth_linguist::update(&crates.join(name), name))
        }
        Task::Check => {
            for name in programs() {
                hearth_linguist::check(&crates.join(name), name)?;
            }
            let shell = hearth_linguist::locales(&crates.join(SHELL))?;
            for name in OTHERS {
                let other = hearth_linguist::locales(&crates.join(name))?;
                ensure!(
                    shell == other,
                    "{SHELL} is in {shell:?}, and {name} in {other:?}"
                );
            }
            Ok(())
        }
    }
}
