//! Disk images and their partitions.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use memchr::memmem;

use crate::{run_command, spawn_error};

/// GPT type of the EFI system partition.
pub const BOOT_PARTITION: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";

/// GPT type of a partition of files, which every system opens.
pub const DATA_PARTITION: &str = "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7";

const MIB: u64 = 1 << 20;
const SECTOR: u64 = 512;

/// The boot loader's configuration in the image.
const LOADER_CONF: &str = include_str!("../../image/mkosi.extra/usr/lib/hearth/loader.conf");

/// How much of an image is searched at a time.
const SEARCH_CHUNK: u64 = 4 << 20;

/// A new random UUID at each read.
const RANDOM_UUID: &str = "/proc/sys/kernel/random/uuid";

/// Offset in bytes of the first partition of the GPT type `kind` in the disk image `image`.
pub fn partition_offset(image: &Path, kind: &str) -> Result<u64> {
    let output = Command::new("sfdisk")
        .arg("--json")
        .arg(image)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|err| spawn_error("sfdisk", err))?;
    if !output.status.success() {
        bail!("`sfdisk` failed with {}", output.status);
    }
    offset_in_table(&output.stdout, kind)
        .with_context(|| format!("no partition of type {kind} in {}", image.display()))
}

/// Offset in bytes of the first occurrence of `pattern` in the disk image `image`, from
/// `start` on.
pub fn find(image: &Path, start: u64, pattern: &[u8]) -> Result<u64> {
    let context = || format!("failed to read {}", image.display());
    let mut file = File::open(image).with_context(context)?;
    file.seek(SeekFrom::Start(start)).with_context(context)?;
    let mut offset = start;
    let mut window = Vec::new();
    loop {
        let read = (&mut file)
            .take(SEARCH_CHUNK)
            .read_to_end(&mut window)
            .with_context(context)?;
        if let Some(position) = memmem::find(&window, pattern) {
            return Ok(offset + position as u64);
        }
        if read == 0 {
            bail!(
                "no {:?} in {}",
                String::from_utf8_lossy(pattern),
                image.display()
            );
        }
        // The pattern may straddle two chunks.
        let searched = window.len().saturating_sub(pattern.len());
        window.drain(..searched);
        offset += searched as u64;
    }
}

/// Copies the disk image `image` to the file `medium`, whose boot loader starts the profile
/// `profile` of the kernel image. The boot partition, its first, gets an identifier of its own:
/// the system finds the disk it was booted from by it.
pub fn copy_to_start(image: &Path, medium: &Path, profile: &str) -> Result<()> {
    fs::copy(image, medium)
        .with_context(|| format!("failed to copy {} to {}", image.display(), medium.display()))?;
    let boot_partition = partition_offset(medium, BOOT_PARTITION)?;
    let mut mcopy = Command::new("mcopy")
        .args(["-o", "-i"])
        .arg(format!("{}@@{boot_partition}", medium.display()))
        .args(["-", "::/loader/loader.conf"])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|err| spawn_error("mcopy", err))?;
    if let Some(mut stdin) = mcopy.stdin.take() {
        writeln!(stdin, "{LOADER_CONF}default hearth_*@{profile}")
            .context("failed to write the boot loader's configuration")?;
    }
    let status = mcopy.wait().context("failed to wait for `mcopy`")?;
    if !status.success() {
        bail!("`mcopy` failed with {status}");
    }
    renew_first_partition_uuid(medium)
}

/// Adds to the disk image `image` a FAT partition `name` of `size` bytes, a file system named
/// `label` that every computer shows.
pub fn append_fat_partition(image: &Path, name: &str, label: &str, size: u64) -> Result<()> {
    let context = || format!("failed to extend {}", image.display());
    let file = File::options()
        .write(true)
        .open(image)
        .with_context(context)?;
    let length = file.metadata().with_context(context)?.len();
    // Partitions start at a whole MiB, and the table's copy follows the last one.
    file.set_len(length.next_multiple_of(MIB) + size + MIB)
        .with_context(context)?;
    drop(file);
    run_command(
        Command::new("sfdisk")
            .args(["--quiet", "--relocate", "gpt-bak-std"])
            .arg(image),
    )?;
    let mut sfdisk = Command::new("sfdisk")
        .args(["--quiet", "--append"])
        .arg(image)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|err| spawn_error("sfdisk", err))?;
    if let Some(mut stdin) = sfdisk.stdin.take() {
        writeln!(
            stdin,
            "type={DATA_PARTITION}, name={name}, size={}MiB",
            size / MIB
        )
        .context("failed to describe the partition")?;
    }
    let status = sfdisk.wait().context("failed to wait for `sfdisk`")?;
    if !status.success() {
        bail!("`sfdisk` failed with {status}");
    }
    let start = partition_offset(image, DATA_PARTITION)?;
    run_command(
        Command::new("mkfs.fat")
            .args(["-F", "32", "-n", label, "--offset"])
            .arg((start / SECTOR).to_string())
            .arg(image)
            .arg((size / 1024).to_string())
            .stdout(Stdio::null()),
    )
}

/// Gives the first partition of the disk image `image` a new unique identifier.
fn renew_first_partition_uuid(image: &Path) -> Result<()> {
    let uuid =
        fs::read_to_string(RANDOM_UUID).with_context(|| format!("failed to read {RANDOM_UUID}"))?;
    let status = Command::new("sfdisk")
        .args(["--quiet", "--part-uuid"])
        .arg(image)
        .args(["1", uuid.trim_end()])
        .status()
        .map_err(|err| spawn_error("sfdisk", err))?;
    if !status.success() {
        bail!("`sfdisk` failed with {status}");
    }
    Ok(())
}

/// Offset in bytes of a partition in the partition table that `sfdisk --json` printed.
fn offset_in_table(table: &[u8], kind: &str) -> Option<u64> {
    let table: serde_json::Value = serde_json::from_slice(table).ok()?;
    let table = &table["partitiontable"];
    let partition = table["partitions"]
        .as_array()?
        .iter()
        .find(|partition| partition["type"] == kind)?;
    Some(partition["start"].as_u64()? * table["sectorsize"].as_u64()?)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn finds_bytes_across_chunks_from_an_offset() -> Result<()> {
        let mut image = tempfile::NamedTempFile::new()?;
        let mut content = vec![0; SEARCH_CHUNK as usize - 3];
        content[..4].copy_from_slice(b"here");
        content.extend_from_slice(b"here");
        image.write_all(&content)?;
        assert_eq!(find(image.path(), 0, b"here")?, 0);
        assert_eq!(find(image.path(), 1, b"here")?, SEARCH_CHUNK - 3);
        assert!(find(image.path(), 0, b"there").is_err());
        Ok(())
    }

    #[test]
    fn a_partition_of_files_is_added_after_the_others() -> Result<()> {
        let image = tempfile::NamedTempFile::new()?;
        image.as_file().set_len(12 * MIB)?;
        let table = "label: gpt\nsize=2MiB, type=uefi\nsize=8MiB, type=linux\n";
        let mut sfdisk = Command::new("sfdisk")
            .arg("--quiet")
            .arg(image.path())
            .stdin(Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = sfdisk.stdin.take() {
            stdin.write_all(table.as_bytes())?;
        }
        assert!(sfdisk.wait()?.success());

        append_fat_partition(image.path(), "files", "FILES", 40 * MIB)?;
        let start = partition_offset(image.path(), DATA_PARTITION)?;
        assert_eq!(start, 11 * MIB);
        assert_eq!(partition_offset(image.path(), BOOT_PARTITION)?, MIB);
        let drive = format!("{}@@{start}", image.path().display());
        run_command(Command::new("mmd").args(["-i", &drive, "::/folder"]))
    }

    #[test]
    fn finds_a_partition_by_its_type() {
        const OTHER: &str = "8484680C-9521-48C6-9C11-B0720656F69E";
        let table = br#"{"partitiontable": {"label": "gpt", "sectorsize": 512, "partitions": [
            {"start": 2048, "type": "C12A7328-F81F-11D2-BA4B-00A0C93EC93B"},
            {"start": 2361344, "type": "8484680C-9521-48C6-9C11-B0720656F69E"}
        ]}}"#;
        assert_eq!(offset_in_table(table, BOOT_PARTITION), Some(2048 * 512));
        assert_eq!(offset_in_table(table, OTHER), Some(2_361_344 * 512));
        assert_eq!(offset_in_table(b"{}", OTHER), None);
    }
}
