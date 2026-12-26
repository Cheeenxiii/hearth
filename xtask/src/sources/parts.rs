//! What the images contain beside the packages: Hearth itself, its crates, and the parts of
//! `parts.toml` that it builds or brings.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};

use super::EXTENSION;
use super::checkout::Checkout;
use super::recipe::Package;
use crate::parts;
use crate::{output, run_command};

/// The part of `parts.toml` that is the recipe of the package Proton is taken from, and the
/// name of that package.
const PROTON: (&str, &str) = ("Recipe of Proton", "proton-cachyos-native");

/// Sources at a commit of a Git repository.
pub struct Pinned {
    name: String,
    address: String,
    commit: String,
    /// Whether it is built with them.
    pub submodules: bool,
}

impl Pinned {
    pub fn title(&self) -> String {
        format!("parts/{}-{}{EXTENSION}", self.name, self.commit)
    }

    /// Writes its files in `directory`. `work` is for files on the way.
    pub fn copy(&self, directory: &Path, work: &Path) -> Result<()> {
        let checkout = Checkout::fetch(&self.address, "commit", &self.commit, work.join("git"))?;
        checkout.copy(directory)?;
        if self.submodules {
            checkout.copy_submodules(directory, &[], work)?;
        }
        if directory.join("Cargo.lock").is_file() {
            vendor(directory, &directory.join("vendor"))?;
        }
        Ok(())
    }
}

/// The parts that an image holds, but those of `elsewhere`, and the package of Proton.
pub fn read(root: &Path, elsewhere: &BTreeMap<String, String>) -> Result<(Vec<Pinned>, Package)> {
    let parts = parts::all(root)?;
    for name in elsewhere.keys() {
        ensure!(
            parts.iter().any(|part| part.name == *name),
            "parts.toml has no {name}"
        );
    }
    let mut proton = None;
    let mut pinned = Vec::new();
    for part in parts {
        if part.images.is_empty() || elsewhere.contains_key(&part.name) {
            continue;
        }
        let commit = part
            .commit
            .with_context(|| format!("{} has no commit", part.name))?;
        if part.name == PROTON.0 {
            proton = Some(Package::cachyos(PROTON.1, &part.version, &commit));
            continue;
        }
        pinned.push(Pinned {
            address: part
                .source
                .with_context(|| format!("{} has no source", part.name))?,
            name: file_name(&part.name),
            commit,
            submodules: part.submodules,
        });
    }
    let proton = proton.with_context(|| format!("parts.toml has no {}", PROTON.0))?;
    Ok((pinned, proton))
}

/// A name for a file, `libslirp-of-melonds-ds` for `libslirp of melonDS DS`.
fn file_name(name: &str) -> String {
    name.split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase()
}

/// Hearth itself, at the commit checked out.
pub struct Hearth {
    commit: String,
}

impl Hearth {
    pub fn new(root: &Path) -> Result<Self> {
        let commit = output(
            Command::new("git")
                .arg("--git-dir")
                .arg(root.join(".git"))
                .args(["rev-parse", "HEAD"]),
        )?;
        Ok(Self {
            commit: String::from_utf8(commit)?.trim_end().to_owned(),
        })
    }

    pub fn title(&self) -> String {
        format!("hearth/hearth-{}{EXTENSION}", self.commit)
    }

    pub fn copy(&self, root: &Path, directory: &Path) -> Result<()> {
        Checkout::local(&root.join(".git"), &self.commit).copy(directory)
    }
}

/// The crates that Hearth is built with, which change less often than itself.
pub struct Crates {
    lock: String,
}

impl Crates {
    pub fn new(root: &Path) -> Result<Self> {
        let sum = output(Command::new("sha256sum").arg(root.join("Cargo.lock")))?;
        let sum = String::from_utf8(sum)?;
        Ok(Self {
            lock: sum.chars().take(40).collect(),
        })
    }

    pub fn title(&self) -> String {
        format!("hearth/crates-{}{EXTENSION}", self.lock)
    }
}

/// Writes the sources of the crates that the project in `project` pins in `directory`.
pub fn vendor(project: &Path, directory: &Path) -> Result<()> {
    run_command(
        Command::new("cargo")
            .args(["vendor", "--quiet", "--locked", "--versioned-dirs"])
            .arg("--manifest-path")
            .arg(project.join("Cargo.toml"))
            .arg(directory)
            // It prints the configuration that a build needs to use them.
            .stdout(Stdio::null()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo_root;
    use crate::sources::Exceptions;

    #[test]
    fn the_parts_of_the_images_are_read() -> Result<()> {
        let root = repo_root();
        let (parts, _) = read(&root, &Exceptions::read(&root)?.parts)?;
        assert!(parts.iter().any(|part| part.name == "inputplumber"));
        assert!(!parts.iter().any(|part| part.name.contains("proton")));
        Ok(())
    }

    #[test]
    fn a_name_becomes_that_of_a_file() {
        assert_eq!(
            file_name("libslirp of melonDS DS"),
            "libslirp-of-melonds-ds"
        );
        assert_eq!(file_name("Manrope, the typeface"), "manrope-the-typeface");
    }
}
