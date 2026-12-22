//! `cargo xtask installer`: makes the installation medium from the image, a disk image to
//! write to a USB drive (ADR 0028).

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::disk::{self, BootPartition};
use crate::repo_root;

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
    BootPartition::open(medium)?.write("loader/loader.conf", LOADER_CONF.as_bytes())?;
    disk::renew_first_partition_uuid(medium)
}
