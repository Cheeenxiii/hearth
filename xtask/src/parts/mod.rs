//! `cargo xtask parts`: what Hearth is made of that ages without it
//! ([ADR 0072](../../../docs/adr/0072-keeping-every-part-current.md)). `parts.toml`
//! names each part, and the file that pins its version.

mod check;
mod list;
mod watch;

use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::Result;
use clap::Subcommand;
use serde::Deserialize;

use crate::repo_root;
use list::List;

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print every part with its version.
    List,
    /// Check, without the network, that parts.toml accounts for every patch and
    /// every pinned commit, and that every version is where it says.
    Check,
    /// Compare every part with its source, try the patches on the newest
    /// version, and print the report.
    Watch,
}

pub fn run(args: &Args) -> Result<()> {
    let root = repo_root();
    match args.command {
        Command::List => {
            for part in all(&root)? {
                println!("{part}");
            }
        }
        Command::Check => {
            let parts = check::run(&root)?;
            println!("{parts} parts checked");
        }
        Command::Watch => print!("{}", watch::report(&all(&root)?)?),
    }
    Ok(())
}

/// A part, with the version that its file pins.
pub struct Part {
    pub name: String,
    /// Its Git repository. The packages of a distribution have none.
    pub source: Option<String>,
    /// The version as it is pinned, which can be the commit itself.
    pub version: String,
    /// The full commit of its source.
    pub commit: Option<String>,
    /// Whether its source needs its Git submodules.
    pub submodules: bool,
    /// The images that hold what is built or taken from its source.
    pub images: Vec<Image>,
    /// Hearth's changes to its source, in the order they are applied.
    pub patches: Vec<PathBuf>,
    follow: Follow,
    /// What shows that a new version works, for whoever updates it.
    test: String,
}

impl fmt::Display for Part {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.name, self.version)?;
        if let Some(source) = &self.source {
            write!(formatter, ", {source}")?;
        }
        if self.submodules {
            formatter.write_str(" and its submodules")?;
        }
        match self.patches.len() {
            0 => {}
            1 => formatter.write_str(", 1 patch")?,
            patches => write!(formatter, ", {patches} patches")?,
        }
        for image in &self.images {
            formatter.write_str(match image {
                Image::X86_64 => ", in the x86-64 image",
                Image::Arm64 => ", in the ARM image",
            })?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
pub enum Image {
    #[serde(rename = "x86-64")]
    X86_64,
    #[serde(rename = "arm64")]
    Arm64,
}

/// What a newer version is compared with.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Follow {
    /// The tags of the source, with [`VERSION`] for the version.
    Releases(String),
    /// The last commit of a branch of the source.
    Branch(String),
    /// Its age: the version is a date, and this is how many days it may have.
    Days(u64),
    /// Nothing, for this reason.
    Nothing(String),
}

/// Stands for the version in a text that surrounds it.
const VERSION: &str = "{}";

/// Every part of the repository at `root`: those of parts.toml and the actions of CI.
pub fn all(root: &Path) -> Result<Vec<Part>> {
    List::read(root)?.parts(root)
}
