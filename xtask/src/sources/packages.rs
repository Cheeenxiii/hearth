//! Which packages an image contains, read from its configuration as mkosi reads it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::{output, recreate_dir, run_command};

/// What several packages may be built from together, at a version.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct Built {
    pub base: String,
    pub version: String,
    /// When it was built, in seconds since 1970.
    pub date: u64,
}

/// What `cargo xtask sources list` writes.
#[derive(Serialize, Deserialize)]
pub struct List {
    pub distribution: Distribution,
    pub packages: BTreeSet<Built>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Distribution {
    Arch,
    ArchLinuxArm,
}

/// The part of `mkosi summary --json` that says what is installed, and from where.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Summary {
    images: Vec<Image>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Image {
    packages: Vec<String>,
    snapshot: Option<String>,
    local_mirror: Option<String>,
}

pub fn list(root: &Path, file: &Path) -> Result<()> {
    let summary = output(
        Command::new("mkosi")
            .arg("--directory")
            .arg(root.join("image"))
            .args(["summary", "--json"]),
    )?;
    let Summary { images } =
        serde_json::from_slice(&summary).context("mkosi's summary is not as expected")?;
    let Some(image) = images.first() else {
        bail!("mkosi describes no image");
    };
    let list = match (&image.local_mirror, &image.snapshot) {
        (Some(mirror), _) => List {
            distribution: Distribution::ArchLinuxArm,
            packages: of_container(mirror)?,
        },
        (None, Some(snapshot)) => List {
            distribution: Distribution::Arch,
            packages: of_images(&images, snapshot)?,
        },
        (None, None) => bail!("image/mkosi.conf names no snapshot"),
    };
    println!("{} packages to publish the sources of", list.packages.len());
    fs::write(file, serde_json::to_vec_pretty(&list)?)
        .with_context(|| format!("failed to write {}", file.display()))
}

/// The packages of the container that builds the ARM image: those of its mirror, which the
/// image is made of, and its own. It is published too (ADR 0050).
fn of_container(mirror: &str) -> Result<BTreeSet<Built>> {
    let mirror = mirror
        .strip_prefix("file://")
        .with_context(|| format!("{mirror} is not in the container"))?;
    let entries = tempfile::tempdir()?;
    extract(&Path::new(mirror).join("core.db"), entries.path())?;
    let mut packages = describe(entries.path())?;
    packages.extend(describe(Path::new("/var/lib/pacman/local"))?);
    Ok(packages.into_iter().map(|(_, package)| package).collect())
}

/// The packages of `images`, from the snapshot of Arch Linux.
fn of_images(images: &[Image], snapshot: &str) -> Result<BTreeSet<Built>> {
    let work = tempfile::tempdir()?;
    let config = work.path().join("pacman.conf");
    let server = format!("https://archive.archlinux.org/repos/{snapshot}/$repo/os/$arch");
    fs::write(
        &config,
        format!(
            "[options]\nArchitecture = auto\nSigLevel = Never\n\
             [core]\nServer = {server}\n[extra]\nServer = {server}\n"
        ),
    )?;
    let databases = work.path().join("databases");
    recreate_dir(&databases.join("local"))?;
    let pacman = |args: &[&str]| {
        let mut command = Command::new("pacman");
        command
            .arg("--config")
            .arg(&config)
            .arg("--dbpath")
            .arg(&databases)
            .args(["--noconfirm", "--sync"])
            .args(args);
        command
    };
    run_command(&mut pacman(&["--refresh"]))?;

    let entries = work.path().join("entries");
    fs::create_dir(&entries)?;
    for repository in ["core", "extra"] {
        extract(&databases.join(format!("sync/{repository}.db")), &entries)?;
    }
    let described: BTreeMap<String, Built> = describe(&entries)?.into_iter().collect();
    let mut packages = BTreeSet::new();
    // Each image is resolved alone, as mkosi does. The initrd is an image too.
    for image in images {
        let names = output(
            pacman(&["--print", "--print-format", "%n", "filesystem"]).args(&image.packages),
        )?;
        for name in String::from_utf8(names)?.lines() {
            let package = described
                .get(name)
                .with_context(|| format!("no database describes {name}"))?;
            packages.insert(package.clone());
        }
    }
    Ok(packages)
}

pub fn read(file: &Path) -> Result<List> {
    let list = fs::read(file).with_context(|| format!("failed to read {}", file.display()))?;
    serde_json::from_slice(&list)
        .with_context(|| format!("{} is not a list of packages", file.display()))
}

fn extract(database: &Path, directory: &Path) -> Result<()> {
    run_command(
        Command::new("tar")
            .arg("--extract")
            .arg("--file")
            .arg(database)
            .arg("--directory")
            .arg(directory),
    )
}

/// The packages of a database of pacman, which has a directory for each, with their names.
fn describe(database: &Path) -> Result<Vec<(String, Built)>> {
    let mut packages = Vec::new();
    for entry in fs::read_dir(database)? {
        let entry = entry?.path();
        if entry.is_dir() {
            packages.push(parse(&fs::read_to_string(entry.join("desc"))?)?);
        }
    }
    Ok(packages)
}

/// The name of a package and what it was built from, in its entry of a database.
fn parse(description: &str) -> Result<(String, Built)> {
    let field = |name: &str| {
        description
            .lines()
            .skip_while(|line| *line != name)
            .nth(1)
            .with_context(|| format!("a package has no {name}"))
    };
    let name = field("%NAME%")?;
    Ok((
        name.to_owned(),
        Built {
            // Older packages do not name what they were built from when it is themselves.
            base: field("%BASE%").unwrap_or(name).to_owned(),
            version: field("%VERSION%")?.to_owned(),
            date: field("%BUILDDATE%")?
                .parse()
                .context("a package has no date")?,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_names_what_the_package_was_built_from() -> Result<()> {
        let entry = "%FILENAME%\nlibgcc-16.2.1-1-x86_64.pkg.tar.zst\n\n%NAME%\nlibgcc\n\n\
                     %BASE%\ngcc\n\n%VERSION%\n16.2.1-1\n\n%BUILDDATE%\n1789501639\n\n";
        let (name, package) = parse(entry)?;
        assert_eq!(name, "libgcc");
        assert_eq!(package.base, "gcc");
        assert_eq!(package.version, "16.2.1-1");
        assert_eq!(package.date, 1_789_501_639);
        let (_, package) = parse(&entry.replace("%BASE%\ngcc\n\n", ""))?;
        assert_eq!(package.base, "libgcc");
        assert!(parse("%NAME%\nlibgcc\n").is_err());
        Ok(())
    }
}
