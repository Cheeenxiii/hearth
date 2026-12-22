//! `cargo xtask image`: builds the disk image with mkosi.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::ValueEnum;

use crate::{recreate_dir, repo_root, run_command, update};

#[derive(clap::Args)]
pub struct Args {
    /// Image variant to build.
    #[arg(long, value_enum, default_value_t = Variant::Prod)]
    variant: Variant,
    /// Directory for mkosi's temporary files [default: mkosi's, /var/tmp].
    /// It must allow overlay mounts, which an overlay file system such as a
    /// container's root does not, and lie outside the repository.
    #[arg(long, value_name = "DIR")]
    workspace_dir: Option<PathBuf>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, ValueEnum)]
pub enum Variant {
    Prod,
    Dev,
}

impl Variant {
    fn name(self) -> &'static str {
        match self {
            Self::Prod => "prod",
            Self::Dev => "dev",
        }
    }

    /// The mkosi profile enabled for this variant, if any.
    fn profile(self) -> Option<&'static str> {
        match self {
            Self::Prod => None,
            Self::Dev => Some("dev"),
        }
    }
}

/// Files made for the image rather than kept under `image/`, relative to the repository root.
const GENERATED_TREE: &str = "out/mkosi/generated";

/// Directories used by mkosi, relative to the repository root.
const MKOSI_DIRS: [&str; 2] = ["out/mkosi/packages", "out/mkosi/build"];

pub fn run(args: &Args) -> Result<()> {
    let root = repo_root();
    let output_dir = root.join("out/image").join(args.variant.name());
    build(
        &root,
        &output_dir,
        args.workspace_dir.as_deref(),
        args.variant,
        None,
    )
}

/// Builds the image into `output_dir`, as `version` instead of the one in
/// `image/mkosi.version` if there is one.
pub fn build(
    root: &Path,
    output_dir: &Path,
    workspace_dir: Option<&Path>,
    variant: Variant,
    version: Option<&str>,
) -> Result<()> {
    let image_dir = root.join("image");

    // mkosi requires these to exist; image/mkosi.conf points its cache and
    // build directories at MKOSI_DIRS.
    let dirs = MKOSI_DIRS.iter().map(|dir| root.join(dir));
    for dir in dirs.chain(workspace_dir.map(Path::to_owned)) {
        fs::create_dir_all(&dir).with_context(|| format!("failed to create {}", dir.display()))?;
    }

    let generated = root.join(GENERATED_TREE);
    update::export_key(root, &generated)?;
    // The partitions' file names hold their UUIDs, so an earlier build's would stay.
    recreate_dir(output_dir)?;
    run_command(Command::new("mkosi").args(mkosi_args(
        &image_dir,
        &generated,
        output_dir,
        workspace_dir,
        variant,
        version,
    )))?;

    let image = output_dir.join("hearth.raw");
    if !image.is_file() {
        bail!("mkosi succeeded but {} is missing", image.display());
    }
    println!("image: {}", image.display());
    Ok(())
}

fn mkosi_args(
    image_dir: &Path,
    generated: &Path,
    output_dir: &Path,
    workspace_dir: Option<&Path>,
    variant: Variant,
    version: Option<&str>,
) -> Vec<String> {
    let mut args = vec![
        "--directory".to_owned(),
        image_dir.display().to_string(),
        "--extra-tree".to_owned(),
        generated.display().to_string(),
        "--output-directory".to_owned(),
        output_dir.display().to_string(),
    ];
    if let Some(dir) = workspace_dir {
        args.extend([
            "--workspace-directory".to_owned(),
            dir.display().to_string(),
        ]);
    }
    if let Some(profile) = variant.profile() {
        args.extend(["--profile".to_owned(), profile.to_owned()]);
    }
    if let Some(version) = version {
        args.extend(["--image-version".to_owned(), version.to_owned()]);
    }
    args.extend(["--force".to_owned(), "build".to_owned()]);
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(workspace_dir: Option<&str>, variant: Variant, version: Option<&str>) -> Vec<String> {
        mkosi_args(
            Path::new("/r/image"),
            Path::new("/r/generated"),
            Path::new("/r/o"),
            workspace_dir.map(Path::new),
            variant,
            version,
        )
    }

    #[test]
    fn prod_build_has_no_profile() {
        assert_eq!(
            args(None, Variant::Prod, None),
            [
                "--directory",
                "/r/image",
                "--extra-tree",
                "/r/generated",
                "--output-directory",
                "/r/o",
                "--force",
                "build",
            ]
        );
    }

    /// The first boot copies `/etc` to the state partition, which no update reaches
    /// (ADR 0019).
    #[test]
    fn the_image_configures_nothing_in_etc() {
        assert!(!repo_root().join("image/mkosi.extra/etc").exists());
    }

    #[test]
    fn dev_build_enables_dev_profile() {
        let args = args(None, Variant::Dev, None);
        assert_eq!(args[6..], ["--profile", "dev", "--force", "build"]);
    }

    #[test]
    fn workspace_directory_and_version_are_passed_through() {
        let args = args(Some("/tmp/w"), Variant::Prod, Some("1.2"));
        assert_eq!(
            args[6..10],
            ["--workspace-directory", "/tmp/w", "--image-version", "1.2"]
        );
    }
}
