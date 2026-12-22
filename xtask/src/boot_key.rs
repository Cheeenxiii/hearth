//! The key that signs the boot loader and the kernel image for Secure Boot (ADR 0027).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};

use crate::{recreate_dir, run_command};

const PRIVATE_KEY: &str = "key.pem";
const CERTIFICATE: &str = "certificate.pem";

pub struct BootKey {
    pub private_key: PathBuf,
    pub certificate: PathBuf,
}

impl BootKey {
    /// The key in `out/`, made on first use. It signs test images only.
    pub fn open(root: &Path) -> Result<Self> {
        let dir = key_dir(root);
        if !dir.exists() {
            // Renamed once complete, so that an interrupted run leaves no half of a key.
            let new = dir.with_extension("new");
            recreate_dir(&new)?;
            // Firmware does not look at the dates.
            run_command(
                Command::new("openssl")
                    .args(["req", "-x509", "-newkey", "rsa:2048", "-noenc"])
                    .args(["-days", "3650", "-subj", "/CN=Hearth test images"])
                    .arg("-keyout")
                    .arg(new.join(PRIVATE_KEY))
                    .arg("-out")
                    .arg(new.join(CERTIFICATE)),
            )?;
            fs::rename(&new, &dir)
                .with_context(|| format!("failed to create {}", dir.display()))?;
        }
        Ok(Self {
            private_key: dir.join(PRIVATE_KEY),
            certificate: certificate(root),
        })
    }
}

/// What a machine must trust to start the images built here.
pub fn certificate(root: &Path) -> PathBuf {
    key_dir(root).join(CERTIFICATE)
}

fn key_dir(root: &Path) -> PathBuf {
    root.join("out/boot-key")
}
