//! `cargo xtask translations`: keeps the translation files of the shell
//! (ADR 0030).

use anyhow::Result;
use hearth_linguist::{Program, Task};

use crate::repo_root;

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    task: Task,
}

pub fn run(args: &Args) -> Result<()> {
    Program {
        root: &repo_root().join("crates/hearth-shell"),
        name: "hearth-shell",
        sources: &["qml", "cpp"],
        prefix: "hearth",
        source_locale: "en_GB",
    }
    .run(args.task)
}
