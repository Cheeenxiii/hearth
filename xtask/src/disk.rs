//! Partitions of a disk image.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

use crate::spawn_error;

/// GPT types of the EFI system partition and of the x86-64 system partition (`usr-x86-64`).
pub const BOOT_PARTITION: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
pub const SYSTEM_PARTITION: &str = "8484680C-9521-48C6-9C11-B0720656F69E";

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
