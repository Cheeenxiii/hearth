//! `cargo xtask libraries`: checks and builds the libraries of `libraries/`, which Hearth's
//! engines load and no package of the image brings as they need them
//! ([ADR 0066](../../../docs/adr/0066-games-of-a-computer.md)).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Subcommand;

use super::build::{install_library, make, select};
use super::{Component, load_all};
use crate::repo_root;

/// Where the image installs the libraries.
const LIBRARY_DIR: &str = "usr/lib/hearth";

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check every recipe.
    Check,
    /// Install the libraries, fetching and building those not built yet.
    Build(BuildArgs),
}

#[derive(clap::Args)]
struct BuildArgs {
    /// Directory the libraries are installed under, laid out like the image:
    /// `usr/lib/hearth` and `usr/share/licenses`.
    #[arg(long, value_name = "DIR")]
    destdir: PathBuf,
    /// What the libraries are built with, such as the system's name and version. One
    /// built with anything else is built again.
    #[arg(long, value_name = "TEXT")]
    toolchain: String,
    /// Directory the libraries are built and kept in, as for the cores
    /// [default: target/cores-build].
    #[arg(long, value_name = "DIR")]
    build_dir: Option<PathBuf>,
    /// The libraries to build [default: all].
    libraries: Vec<String>,
}

pub fn run(args: &Args) -> Result<()> {
    let libraries = all(&repo_root())?;
    match &args.command {
        Command::Check => {
            for library in &libraries {
                library.warn_of_unverified("libraries");
            }
            println!("{} libraries checked", libraries.len());
            Ok(())
        }
        Command::Build(args) => build(args, &libraries),
    }
}

/// Every library of the repository at `root`, checked, sorted by name.
pub fn all(root: &Path) -> Result<Vec<Component>> {
    load_all(&root.join("libraries"), load)
}

fn load(dir: &Path, name: &str) -> Result<Component> {
    let library = Component::load(dir, name)?;
    ensure!(
        library.recipe.systems.is_empty() && library.recipe.data.is_empty(),
        "a library runs no system and has no data"
    );
    Ok(library)
}

fn build(args: &BuildArgs, libraries: &[Component]) -> Result<()> {
    for library in select(libraries, &args.libraries, |library| &library.name)? {
        let built = make(library, &args.toolchain, args.build_dir.as_deref())?;
        let file = library
            .recipe
            .output
            .file_name()
            .context("the output has no name")?;
        let to = args.destdir.join(LIBRARY_DIR).join(file);
        install_library(library, &built, &to, &args.destdir)?;
    }
    Ok(())
}
