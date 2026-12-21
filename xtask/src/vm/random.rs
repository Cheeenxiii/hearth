//! Per-run vsock context ids drawn from the kernel's random number generator.

use std::fs::File;
use std::io::Read;

use anyhow::{Context, Result};

const URANDOM: &str = "/dev/urandom";

/// Context ids reserved by AF_VSOCK: 0 (hypervisor), 1 (local), 2 (host) and
/// `VMADDR_CID_ANY` (`u32::MAX`).
const FIRST_GUEST_CID: u32 = 3;
const LAST_GUEST_CID: u32 = u32::MAX - 1;

/// A random vsock context id for the guest.
///
/// vhost-vsock requires every running guest of the host to have its own CID, and
/// QEMU fails to start if the CID is taken. Drawing it from the whole valid range
/// makes a collision between concurrent runs negligible.
pub fn guest_cid() -> Result<u32> {
    Ok(cid_from(u32::from_ne_bytes(bytes()?)))
}

fn bytes() -> Result<[u8; 4]> {
    let mut bytes = [0; 4];
    File::open(URANDOM)
        .and_then(|mut file| file.read_exact(&mut bytes))
        .with_context(|| format!("failed to read {URANDOM}"))?;
    Ok(bytes)
}

/// Maps any `u32` onto the guest CIDs. The modulo bias is below 2^-30.
fn cid_from(value: u32) -> u32 {
    FIRST_GUEST_CID + value % (LAST_GUEST_CID - FIRST_GUEST_CID + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cids_skip_reserved_values() {
        assert_eq!(cid_from(0), 3);
        assert_eq!(cid_from(u32::MAX - 4), u32::MAX - 1);
        assert_eq!(cid_from(u32::MAX - 3), 3);
        assert_eq!(cid_from(u32::MAX), 6);
    }

    #[test]
    fn reads_random_values() -> Result<()> {
        assert!((FIRST_GUEST_CID..=LAST_GUEST_CID).contains(&guest_cid()?));
        Ok(())
    }
}
