//! `cargo xtask licenses`: the notices of the crates linked into the image's
//! programs, and of the boot loaders ([ADR 0039](../../../docs/adr/0039-licence-notices-from-the-build.md)).

mod crates;
pub mod files;
mod kbuild;
pub mod notice;
pub mod rule;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Subcommand;

use crate::cores::compiled;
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
    /// sources, and Rust's standard library.
    Hearth {
        /// The image's tree, with the programs already in `usr/bin` [default: only check].
        #[arg(long, value_name = "DIR")]
        destdir: Option<PathBuf>,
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
    /// U-Boot, with the device trees that come with it.
    UBoot {
        /// U-Boot's source, where it was built.
        #[arg(long, value_name = "DIR")]
        source: PathBuf,
        /// What the names of those device trees start with.
        #[arg(long, value_name = "PREFIX")]
        trees: String,
        /// Where the notices go.
        #[arg(long, value_name = "DIR")]
        output: PathBuf,
    },
    /// Trusted Firmware-A, which starts U-Boot.
    TrustedFirmware {
        /// Its source, where it was built.
        #[arg(long, value_name = "DIR")]
        source: PathBuf,
        /// Where the notices go.
        #[arg(long, value_name = "DIR")]
        output: PathBuf,
    },
}

pub fn run(args: &Args) -> Result<()> {
    match &args.command {
        Command::Hearth { destdir } => hearth(destdir.as_deref()),
        Command::Inputplumber { source, destdir } => {
            let texts = repo_root().join("image/inputplumber/licenses");
            let graph = Graph::load(source, &["inputplumber"], &texts)?;
            println!("{} crates checked", graph.crates.len());
            if let Some(destdir) = destdir {
                graph.install(&destdir.join(LICENSES_DIR))?;
            }
            Ok(())
        }
        Command::UBoot {
            source,
            trees,
            output,
        } => {
            install_texts(&source.join("Licenses"), output)?;
            write_notices(source, &kbuild::sources(source, trees)?, output)
        }
        Command::TrustedFirmware { source, output } => {
            install_texts(&source.join("licenses"), output)?;
            // The text of its own licence, and which files have another.
            copy(
                &source.join("docs/license.rst"),
                &output.join("license.rst"),
                0o644,
            )?;
            write_notices(source, &compiled::sources(source)?, output)
        }
    }
}

/// Installs in `output` the licence texts that a project keeps in the directory `texts`.
fn install_texts(texts: &Path, output: &Path) -> Result<()> {
    for file in files_under(texts)? {
        copy(&texts.join(&file), &output.join(&file), 0o644)?;
    }
    Ok(())
}

/// Writes in `output` the notices of `sources`, files of the directory `source`.
fn write_notices(source: &Path, sources: &[PathBuf], output: &Path) -> Result<()> {
    let notices = notice::collect(source, sources)?;
    let path = output.join("NOTICES");
    fs::write(&path, notices).with_context(|| format!("failed to write {}", path.display()))
}

fn hearth(destdir: Option<&Path>) -> Result<()> {
    let root = repo_root();
    let graph = Graph::load(&root, &PACKAGES, &root.join("image/licenses"))?;
    println!("{} crates checked", graph.crates.len());
    let sources = tagged_sources(&root, &graph.own)?;
    let notices = notice::collect(&root, &sources)?;
    for source in &sources {
        ensure!(
            notices.lines().any(|line| Path::new(line) == source),
            "no notice was found in {}",
            source.display()
        );
    }
    let Some(destdir) = destdir else {
        return Ok(());
    };
    check_programs(&destdir.join("usr/bin"))?;
    let licenses = destdir.join(LICENSES_DIR);
    graph.install(&licenses)?;

    let hearth = licenses.join("hearth");
    for file in files_under(&root.join("LICENSES"))? {
        copy(
            &root.join("LICENSES").join(&file),
            &hearth.join(&file),
            0o644,
        )?;
    }
    let path = hearth.join("NOTICES");
    fs::write(&path, notices).with_context(|| format!("failed to write {}", path.display()))?;

    copy(
        &crates::sysroot()?.join("share/doc/rust/COPYRIGHT-library.html"),
        &licenses.join("rust/COPYRIGHT-library.html"),
        0o644,
    )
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
