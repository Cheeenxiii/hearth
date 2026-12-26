//! The drive that the player prepares for games: a USB disk that is plugged in while the
//! guest runs, and unplugged without a word to it.

use std::fs::File;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde_json::json;

use super::qmp::Qmp;

/// The name of the disk for QEMU, plugged in or not.
const DISK: &str = "games-drive";
/// The disk is a sparse file.
const SIZE: u64 = 4 << 30;

pub struct GamesDrive {
    image: PathBuf,
    /// Whether QEMU opened the file, which it keeps while the disk is unplugged.
    opened: bool,
}

impl GamesDrive {
    /// Creates an empty disk in the file `image`.
    pub fn create(image: PathBuf) -> Result<Self> {
        File::create(&image)
            .and_then(|file| file.set_len(SIZE))
            .with_context(|| format!("failed to create {}", image.display()))?;
        Ok(Self {
            image,
            opened: false,
        })
    }

    pub fn plug_in(&mut self, qmp: &mut Qmp) -> Result<()> {
        if !self.opened {
            let file = json!({ "driver": "file", "filename": self.image.display().to_string() });
            let disk = json!({ "driver": "raw", "node-name": DISK, "file": file });
            qmp.execute("blockdev-add", Some(disk))?;
            self.opened = true;
        }
        let device = json!({
            "driver": "usb-storage",
            "bus": "usb.0",
            "id": DISK,
            "drive": DISK,
        });
        qmp.execute("device_add", Some(device))?;
        Ok(())
    }

    pub fn unplug(&self, qmp: &mut Qmp) -> Result<()> {
        qmp.execute("device_del", Some(json!({ "id": DISK })))?;
        Ok(())
    }
}
