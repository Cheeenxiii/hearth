//! Families of machines whose image has packages of its own (ADR 0069), and the cards that
//! start them.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs};

use anyhow::{Context, Result, bail};

use crate::{image, recreate_dir, repo_root, run_command, self_test, spawn_error};

/// What the families and the Chromebooks fetch the same U-Boot with.
const FETCH_U_BOOT: &str = "fetch-u-boot.sh";

#[derive(clap::Args)]
pub struct CardArgs {
    /// Family of the machine, a directory of `image/arm64`.
    family: String,
    /// The machine, as the family names it.
    machine: String,
    /// Disk image to start [default: out/image/<family>/prod/hearth.raw]
    #[arg(long, value_name = "PATH")]
    image: Option<PathBuf>,
    /// Make the card that tests the machine and holds its report (ADR 0061), rather than a
    /// console's.
    #[arg(long)]
    self_test: bool,
}

/// `cargo xtask card`: makes the image to write to a card for one machine.
pub fn card(args: &CardArgs) -> Result<()> {
    let root = repo_root();
    let family = Family::open(&root, &args.family)?;
    let loader = family
        .output
        .join("loaders")
        .join(format!("{}.bin", args.machine));
    if !loader.is_file() {
        bail!(
            "no boot loader is built for a machine named {}: {} is missing",
            args.machine,
            loader.display()
        );
    }
    let image = args
        .image
        .clone()
        .unwrap_or_else(|| image::output_dir(&root, Some(&args.family), "prod").join("hearth.raw"));
    let dir = root.join("out/card");
    fs::create_dir_all(&dir).with_context(|| format!("failed to create {}", dir.display()))?;
    let kind = if args.self_test { "self-test-" } else { "" };
    let card = dir.join(format!("hearth-{kind}{}.raw", args.machine));
    if args.self_test {
        self_test::make(&image, &card)?;
    } else {
        fs::copy(&image, &card)
            .with_context(|| format!("failed to copy {} to {}", image.display(), card.display()))?;
    }
    run_command(
        Command::new(family.sources.join("loaders/write.sh"))
            .arg(&loader)
            .arg(&card),
    )?;
    println!("card: {}", card.display());
    Ok(())
}

/// The identifier of the image that has no family, `ImageId=` in mkosi's configuration.
pub const IMAGE_ID: &str = "hearth";

/// The identifier of the image, that of `family` if there is one. The files of an update start
/// with it, so a console takes its own only.
pub fn image_id(family: Option<&str>) -> String {
    match family {
        Some(family) => format!("{IMAGE_ID}-{family}"),
        None => IMAGE_ID.to_owned(),
    }
}

pub struct Family {
    /// Its recipes, `image/arm64/<name>`.
    sources: PathBuf,
    /// What they build, where its mkosi profile looks for the packages.
    output: PathBuf,
}

impl Family {
    pub fn open(root: &Path, name: &str) -> Result<Self> {
        let family = Self {
            sources: root.join("image/arm64").join(name),
            output: root.join("out/families").join(name),
        };
        if !family.sources.join("packages/build.sh").is_file() {
            bail!("no family of machines is named {name}");
        }
        Ok(family)
    }

    /// Builds the packages that its image takes in place of others, and the boot loader of each
    /// machine. `distribution` says which packages they are built from and with.
    pub fn build(&self, distribution: &str) -> Result<()> {
        self.build_part("packages", &[], distribution)?;
        self.build_part("loaders", &[FETCH_U_BOOT], distribution)
    }

    /// Runs `<part>/build.sh <work> <output>`, unless nothing it reads has changed since. The
    /// script finds this program in `XTASK`.
    /// It reads its own directory, and `shared` beside those of the families.
    fn build_part(&self, part: &str, shared: &[&str], distribution: &str) -> Result<()> {
        let output = self.output.join(part);
        let marker = self.output.join(format!("{part}.inputs"));
        let inputs = {
            let mut files = files_under(&self.sources.join(part))?;
            files.extend(shared.iter().map(|name| self.sources.with_file_name(name)));
            format!("{distribution}\n{}", hashes(&files)?)
        };
        if fs::read_to_string(&marker).is_ok_and(|built| built == inputs) {
            return Ok(());
        }
        recreate_dir(&output)?;
        let work = self.output.join("work");
        recreate_dir(&work)?;
        let xtask = env::current_exe().context("the path of this program is unknown")?;
        run_command(
            Command::new(self.sources.join(part).join("build.sh"))
                .arg(&work)
                .arg(&output)
                .env("XTASK", &xtask),
        )?;
        fs::remove_dir_all(&work)
            .with_context(|| format!("failed to remove {}", work.display()))?;
        fs::write(&marker, inputs).with_context(|| format!("failed to write {}", marker.display()))
    }
}

/// The files under `dir`, sorted.
fn files_under(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(dir) = pending.pop() {
        let entries =
            fs::read_dir(&dir).with_context(|| format!("failed to list {}", dir.display()))?;
        for entry in entries {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                pending.push(entry.path());
            } else {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    Ok(files)
}

/// The hash and the name of each of `files`.
fn hashes(files: &[PathBuf]) -> Result<String> {
    let output = Command::new("sha256sum")
        .args(files)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|err| spawn_error("sha256sum", err))?;
    if !output.status.success() {
        bail!("`sha256sum` failed with {}", output.status);
    }
    String::from_utf8(output.stdout).context("the name of a file is not text")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A family whose recipes add a line to `<root>/runs` each time they run.
    fn family(root: &Path) -> Result<Family> {
        for part in ["packages", "loaders"] {
            let dir = root.join("image/arm64/f").join(part);
            fs::create_dir_all(&dir)?;
            let script = dir.join("build.sh");
            let text = format!("#!/bin/sh\necho {part} >> '{}/runs'\n", root.display());
            fs::write(&script, text)?;
            run_command(Command::new("chmod").arg("+x").arg(&script))?;
        }
        fs::write(root.join("image/arm64").join(FETCH_U_BOOT), "one")?;
        Family::open(root, "f")
    }

    #[test]
    fn a_part_is_built_again_only_when_its_recipe_or_the_packages_change() -> Result<()> {
        let root = tempfile::tempdir()?;
        let family = family(root.path())?;
        let runs = || fs::read_to_string(root.path().join("runs"));

        family.build("date 1")?;
        family.build("date 1")?;
        assert_eq!(runs()?, "packages\nloaders\n");

        fs::write(family.sources.join("loaders/machines"), "one")?;
        family.build("date 1")?;
        assert_eq!(runs()?, "packages\nloaders\nloaders\n");

        fs::write(root.path().join("image/arm64").join(FETCH_U_BOOT), "two")?;
        family.build("date 1")?;
        assert_eq!(runs()?, "packages\nloaders\nloaders\nloaders\n");

        family.build("date 2")?;
        assert_eq!(
            runs()?,
            "packages\nloaders\nloaders\nloaders\npackages\nloaders\n"
        );
        Ok(())
    }

    #[test]
    fn an_image_has_the_identifier_that_its_updates_have() -> Result<()> {
        let image = repo_root().join("image");
        let check = |config: PathBuf, family: Option<&str>| -> Result<()> {
            let config = fs::read_to_string(config)?;
            // mkosi reads `%i` as it is at that line: a file that changes one repeats the other.
            let lines = [
                format!("ImageId={}", image_id(family)),
                "UnifiedKernelImageFormat=%i_%v".to_owned(),
            ];
            for line in lines {
                assert!(config.lines().any(|found| found == line), "{line}");
            }
            Ok(())
        };
        check(image.join("mkosi.conf"), None)?;
        for entry in fs::read_dir(image.join("arm64"))? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if Family::open(&repo_root(), &name).is_ok() {
                let profile = image.join("mkosi.profiles").join(&name);
                check(profile.join("mkosi.conf"), Some(&name))?;
            }
        }
        Ok(())
    }

    #[test]
    fn an_unknown_family_is_refused() -> Result<()> {
        let root = tempfile::tempdir()?;
        assert!(Family::open(root.path(), "f").is_err());
        Ok(())
    }
}
