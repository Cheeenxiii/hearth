//! `cargo xtask licenses`: the notices of the crates linked into the image's
//! programs and the home service ([ADR 0039](../../../docs/adr/0039-licence-notices-from-the-build.md)).

mod crates;
pub mod files;
pub mod notice;
pub mod rule;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Subcommand;

use crate::repo_root;
use crates::Graph;
use files::{copy, files_under};

/// Hearth's own programs in the image.
const PROGRAMS: [&str; 9] = [
    "hearth-compositor",
    "hearth-disc",
    "hearth-emu",
    "hearth-machine",
    "hearth-native",
    "hearth-pc",
    "hearth-recovery",
    "hearth-report",
    "hearth-shell",
];

/// The packages that build them.
const PACKAGES: [&str; 9] = [
    "hearth-compositor",
    "hearth-emu",
    "hearth-library",
    "hearth-machine",
    "hearth-native",
    "hearth-pc",
    "hearth-recovery",
    "hearth-report",
    "hearth-shell",
];

/// The home service, which is published apart from the image.
const HOME: &str = "hearth-home";

/// Where the image installs licence texts and notices.
const LICENSES_DIR: &str = "usr/share/licenses";

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// The crates of Hearth's programs, the code from other projects in its own
    /// sources, and Rust's standard library. Checks those of the home service too.
    Hearth {
        /// The image's tree, with the programs already in `usr/bin` [default: only check].
        #[arg(long, value_name = "DIR")]
        destdir: Option<PathBuf>,
    },
    /// The same for the static builds of the home service, with the C library.
    Home {
        /// The tree of the container.
        #[arg(long, value_name = "DIR")]
        destdir: PathBuf,
    },
    /// The crates of InputPlumber.
    Inputplumber {
        /// InputPlumber's source, with Hearth's patches applied.
        #[arg(long, value_name = "DIR")]
        source: PathBuf,
        /// The image's tree [default: only check].
        #[arg(long, value_name = "DIR")]
        destdir: Option<PathBuf>,
    },
}

pub fn run(args: &Args) -> Result<()> {
    match &args.command {
        Command::Hearth { destdir } => hearth(destdir.as_deref()),
        Command::Home { destdir } => home(&destdir.join(LICENSES_DIR)),
        Command::Inputplumber { source, destdir } => {
            let texts = repo_root().join("image/inputplumber/licenses");
            let graph = Graph::load(source, &["inputplumber"], &texts)?;
            check_used(&graph.unused)?;
            println!("{} crates checked", graph.crates.len());
            if let Some(destdir) = destdir {
                graph.install(&destdir.join(LICENSES_DIR))?;
            }
            Ok(())
        }
    }
}

fn hearth(destdir: Option<&Path>) -> Result<()> {
    let image = Notices::collect(&PACKAGES)?;
    let home = Notices::collect(&[HOME])?;
    check_used(&(&image.graph.unused & &home.graph.unused))?;
    let Some(destdir) = destdir else {
        return Ok(());
    };
    check_programs(&destdir.join("usr/bin"))?;
    image.install(&destdir.join(LICENSES_DIR))
}

fn home(licenses: &Path) -> Result<()> {
    Notices::collect(&[HOME])?.install(licenses)?;
    copy(
        &repo_root().join("crates/hearth-home/dist/licenses/musl.txt"),
        &licenses.join("musl/COPYRIGHT"),
        0o644,
    )
}

/// Fails if a text is kept for a crate that nothing is built from.
fn check_used(unused: &BTreeSet<String>) -> Result<()> {
    ensure!(
        unused.is_empty(),
        "crates.toml names crates that are not used: {unused:?}"
    );
    Ok(())
}

/// What comes with programs of Hearth.
struct Notices {
    graph: Graph,
    /// The notices of the code from other projects in Hearth's own sources.
    sources: String,
}

impl Notices {
    /// Checks and collects those of the programs that `packages` build.
    fn collect(packages: &[&str]) -> Result<Self> {
        let root = repo_root();
        let graph = Graph::load(&root, packages, &root.join("image/licenses"))?;
        println!("{} crates checked", graph.crates.len());
        let tagged = tagged_sources(&root, &graph.own)?;
        let sources = notice::collect(&root, &tagged)?;
        for source in &tagged {
            ensure!(
                sources.lines().any(|line| Path::new(line) == source),
                "no notice was found in {}",
                source.display()
            );
        }
        Ok(Self { graph, sources })
    }

    fn install(&self, licenses: &Path) -> Result<()> {
        let root = repo_root();
        self.graph.install(licenses)?;
        let hearth = licenses.join("hearth");
        for file in files_under(&root.join("LICENSES"))? {
            copy(
                &root.join("LICENSES").join(&file),
                &hearth.join(&file),
                0o644,
            )?;
        }
        let path = hearth.join("NOTICES");
        fs::write(&path, &self.sources)
            .with_context(|| format!("failed to write {}", path.display()))?;
        copy(
            &crates::sysroot()?.join("share/doc/rust/COPYRIGHT-library.html"),
            &licenses.join("rust/COPYRIGHT-library.html"),
            0o644,
        )
    }
}

/// Fails unless [`PROGRAMS`] are the programs of Hearth in `bin`.
fn check_programs(bin: &Path) -> Result<()> {
    let installed: BTreeSet<_> = files_under(bin)?
        .into_iter()
        .map(|file| file.display().to_string())
        .filter(|name| name.starts_with("hearth-"))
        .collect();
    ensure!(
        installed.iter().eq(PROGRAMS.iter()),
        "the image has the programs {installed:?} of Hearth, and the notices cover {PROGRAMS:?}"
    );
    Ok(())
}

/// The files of the crates in `directories` that carry a licence tag of their own:
/// those that come from another project (`REUSE.toml`).
fn tagged_sources(root: &Path, directories: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut tagged = Vec::new();
    for directory in directories {
        let directory = directory
            .strip_prefix(root)
            .context("a crate of Hearth is outside of the repository")?;
        for file in files_under(&root.join(directory))? {
            let file = directory.join(file);
            let bytes = fs::read(root.join(&file))
                .with_context(|| format!("failed to read {}", file.display()))?;
            if memchr::memmem::find(&bytes, b"SPDX-License-Identifier").is_some() {
                tagged.push(file);
            }
        }
    }
    tagged.sort();
    Ok(tagged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notices_cover_exactly_the_programs_of_the_image() -> Result<()> {
        let bin = tempfile::tempdir()?;
        for name in PROGRAMS.iter().chain(&["inputplumber"]) {
            fs::write(bin.path().join(name), "")?;
        }
        check_programs(bin.path())?;
        fs::write(bin.path().join("hearth-new"), "")?;
        assert!(check_programs(bin.path()).is_err());
        Ok(())
    }

    #[test]
    fn only_the_files_with_a_licence_tag_are_collected() -> Result<()> {
        let root = tempfile::tempdir()?;
        let shaders = root.path().join("game/shaders");
        fs::create_dir_all(&shaders)?;
        // Split, so that this file does not carry the tag itself.
        let tag = concat!("// SPDX-License-", "Identifier: MIT");
        fs::write(shaders.join("ported.frag"), tag)?;
        fs::write(shaders.join("own.frag"), "void main() {}")?;
        assert_eq!(
            tagged_sources(root.path(), &[root.path().join("game")])?,
            [PathBuf::from("game/shaders/ported.frag")]
        );
        Ok(())
    }
}
