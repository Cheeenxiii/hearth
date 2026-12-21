//! `cargo xtask image`: builds the disk image with mkosi.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::ValueEnum;

use crate::{repo_root, run_command};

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
enum Variant {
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

/// Directories used by mkosi, relative to the repository root.
const MKOSI_DIRS: [&str; 2] = ["out/mkosi/packages", "out/mkosi/build"];

pub fn run(args: &Args) -> Result<()> {
    let root = repo_root();
    let image_dir = root.join("image");

    // mkosi requires these to exist; image/mkosi.conf points its cache and
    // build directories at MKOSI_DIRS.
    let dirs = MKOSI_DIRS.iter().map(|dir| root.join(dir));
    for dir in dirs.chain(args.workspace_dir.clone()) {
        fs::create_dir_all(&dir).with_context(|| format!("failed to create {}", dir.display()))?;
    }

    let output_dir = root.join("out/image").join(args.variant.name());
    run_command(Command::new("mkosi").args(mkosi_args(
        &image_dir,
        &output_dir,
        args.workspace_dir.as_deref(),
        args.variant,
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
    output_dir: &Path,
    workspace_dir: Option<&Path>,
    variant: Variant,
) -> Vec<String> {
    let mut args = vec![
        "--directory".to_owned(),
        image_dir.display().to_string(),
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
    args.extend(["--force".to_owned(), "build".to_owned()]);
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prod_build_has_no_profile() {
        let args = mkosi_args(
            Path::new("/repo/image"),
            Path::new("/repo/out/image/prod"),
            None,
            Variant::Prod,
        );
        assert_eq!(
            args,
            [
                "--directory",
                "/repo/image",
                "--output-directory",
                "/repo/out/image/prod",
                "--force",
                "build",
            ]
        );
    }

    #[test]
    fn dev_build_enables_dev_profile() {
        let args = mkosi_args(Path::new("/r/image"), Path::new("/r/o"), None, Variant::Dev);
        assert_eq!(args[4..], ["--profile", "dev", "--force", "build"]);
    }

    #[test]
    fn workspace_directory_is_passed_through() {
        let args = mkosi_args(
            Path::new("/r/image"),
            Path::new("/r/o"),
            Some(Path::new("/tmp/w")),
            Variant::Prod,
        );
        assert_eq!(args[4..6], ["--workspace-directory", "/tmp/w"]);
    }
}
