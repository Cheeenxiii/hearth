//! Partitions of a disk image.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use memchr::memmem;

use crate::{run_command, spawn_error};

/// GPT types of the EFI system partition and of the x86-64 system partition (`usr-x86-64`).
pub const BOOT_PARTITION: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
pub const SYSTEM_PARTITION: &str = "8484680C-9521-48C6-9C11-B0720656F69E";

/// How much of an image is searched at a time.
const SEARCH_CHUNK: u64 = 4 << 20;

/// A new random UUID at each read.
const RANDOM_UUID: &str = "/proc/sys/kernel/random/uuid";

/// The FAT file system of the boot partition of a disk image.
pub struct BootPartition(String);

impl BootPartition {
    pub fn open(image: &Path) -> Result<Self> {
        let offset = partition_offset(image, BOOT_PARTITION)?;
        Ok(Self(format!("{}@@{offset}", image.display())))
    }

    /// Content of the file at `path`, which may be a pattern that matches one file.
    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        let output = self
            .mtool("mtype", path)
            .stderr(Stdio::inherit())
            .output()
            .map_err(|err| spawn_error("mtype", err))?;
        if !output.status.success() {
            bail!("`mtype` failed with {}", output.status);
        }
        Ok(output.stdout)
    }

    /// Creates or replaces the file at `path`.
    pub fn write(&self, path: &str, content: &[u8]) -> Result<()> {
        let mut mcopy = Command::new("mcopy")
            .args(["-o", "-i", &self.0, "-", &format!("::/{path}")])
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|err| spawn_error("mcopy", err))?;
        if let Some(mut stdin) = mcopy.stdin.take() {
            stdin
                .write_all(content)
                .with_context(|| format!("failed to write {path} to the boot partition"))?;
        }
        let status = mcopy.wait().context("failed to wait for `mcopy`")?;
        if !status.success() {
            bail!("`mcopy` failed with {status}");
        }
        Ok(())
    }

    pub fn make_dir(&self, path: &str) -> Result<()> {
        run_command(&mut self.mtool("mmd", path))
    }

    pub fn remove_dir(&self, path: &str) -> Result<()> {
        run_command(&mut self.mtool("mdeltree", path))
    }

    fn mtool(&self, program: &str, path: &str) -> Command {
        let mut command = Command::new(program);
        command.args(["-i", &self.0, &format!("::/{path}")]);
        command
    }
}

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

/// Gives the first partition of the disk image `image` a new unique identifier.
pub fn renew_first_partition_uuid(image: &Path) -> Result<()> {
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
    fn finds_a_partition_by_its_type() {
        let table = br#"{"partitiontable": {"label": "gpt", "sectorsize": 512, "partitions": [
            {"start": 2048, "type": "C12A7328-F81F-11D2-BA4B-00A0C93EC93B"},
            {"start": 2361344, "type": "8484680C-9521-48C6-9C11-B0720656F69E"}
        ]}}"#;
        assert_eq!(offset_in_table(table, BOOT_PARTITION), Some(2048 * 512));
        assert_eq!(
            offset_in_table(table, SYSTEM_PARTITION),
            Some(2_361_344 * 512)
        );
        assert_eq!(offset_in_table(b"{}", SYSTEM_PARTITION), None);
    }
}
