//! `cargo xtask installer`: makes the installation medium from the image, a disk image to
//! write to a USB drive (ADR 0028).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

use crate::disk::{self, BOOT_PARTITION};
use crate::{repo_root, spawn_error};

/// The boot loader's configuration on the medium: the image's, but it starts the `installer`
/// profile of the kernel image (`image/mkosi.uki-profiles/installer.conf`).
const LOADER_CONF: &str = concat!(
    include_str!("../../image/mkosi.extra/usr/lib/hearth/loader.conf"),
    "default hearth_*@installer\n"
);

#[derive(clap::Args)]
pub struct Args {
    /// Disk image to install [default: out/image/prod/hearth.raw]
    #[arg(long, value_name = "PATH")]
    image: Option<PathBuf>,
}

pub fn run(args: &Args) -> Result<()> {
    let root = repo_root();
    let image = args
        .image
        .clone()
        .unwrap_or_else(|| root.join("out/image/prod/hearth.raw"));
    let dir = root.join("out/installer");
    fs::create_dir_all(&dir).with_context(|| format!("failed to create {}", dir.display()))?;
    let medium = dir.join("hearth-installer.raw");
    make(&image, &medium)?;
    println!("installation medium: {}", medium.display());
    Ok(())
}

/// Makes the file `medium` from the disk image `image`. The boot partition, its first, gets
/// an identifier of its own: the system finds the disk it was booted from by it.
pub fn make(image: &Path, medium: &Path) -> Result<()> {
    fs::copy(image, medium)
        .with_context(|| format!("failed to copy {} to {}", image.display(), medium.display()))?;
    let boot_partition = disk::partition_offset(medium, BOOT_PARTITION)?;
    let mut mcopy = Command::new("mcopy")
        .args(["-o", "-i"])
        .arg(format!("{}@@{boot_partition}", medium.display()))
        .args(["-", "::/loader/loader.conf"])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|err| spawn_error("mcopy", err))?;
    if let Some(mut stdin) = mcopy.stdin.take() {
        stdin
            .write_all(LOADER_CONF.as_bytes())
            .context("failed to write the boot loader's configuration")?;
    }
    let status = mcopy.wait().context("failed to wait for `mcopy`")?;
    if !status.success() {
        bail!("`mcopy` failed with {status}");
    }
    disk::renew_first_partition_uuid(medium)
}
