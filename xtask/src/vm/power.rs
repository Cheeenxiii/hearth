//! Power cuts at random instants of an update.
//!
//! A cut resets the machine: the guest's memory is gone, and the disk keeps what the guest
//! had written to it. What a drive's own cache would lose is not simulated.

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::Value;

use super::qemu;
use super::qmp::Qmp;
use super::random;

/// Longest wait between the write that arms a cut and the cut itself. It spreads the cuts
/// between two writes, and past the last one.
const MAX_DELAY: Duration = Duration::from_secs(1);

/// The power cuts of a run, at most one in each boot.
pub struct PowerCuts {
    /// Size in bytes of what the update being applied writes to the disk.
    update_size: u64,
    left: u32,
    /// Boot in which the latest cut was armed.
    boot: Option<String>,
    armed: Option<Armed>,
    /// What the update had written to the disk at each cut, in bytes.
    done: Vec<u64>,
}

struct Armed {
    qmp: Qmp,
    /// Bytes written to the disk when the update started.
    start: u64,
    /// Bytes that the update writes before the cut.
    written: u64,
    delay: Duration,
    /// When to cut, once the update has written that much.
    due: Option<Instant>,
}

impl PowerCuts {
    pub fn new(count: u32, update_size: u64) -> Self {
        Self {
            update_size,
            left: count,
            boot: None,
            armed: None,
            done: Vec::new(),
        }
    }

    /// Follows the guest into the boot `boot`: arms a cut, if one is left, once the update
    /// has started there, and gives it up if the update ended with a restart before it.
    pub fn follow(&mut self, boot: &str, update_started: bool, qmp_socket: &Path) -> Result<()> {
        if self.boot.as_deref() == Some(boot) {
            return Ok(());
        }
        self.armed = None;
        if self.left == 0 || !update_started {
            return Ok(());
        }
        let mut qmp = Qmp::connect(qmp_socket)?;
        let start = disk_bytes_written(&mut qmp)?;
        self.boot = Some(boot.to_owned());
        self.armed = Some(Armed {
            qmp,
            start,
            written: random::below(self.update_size)?,
            delay: Duration::from_millis(random::below(MAX_DELAY.as_millis() as u64)?),
            due: None,
        });
        Ok(())
    }

    pub fn is_armed(&self) -> bool {
        self.armed.is_some()
    }

    /// Cuts the power if the armed cut is due, and reports whether it did.
    pub fn poll(&mut self) -> Result<bool> {
        let Some(armed) = &mut self.armed else {
            return Ok(false);
        };
        let written = disk_bytes_written(&mut armed.qmp)?.saturating_sub(armed.start);
        if written < armed.written {
            return Ok(false);
        }
        if Instant::now()
            < *armed
                .due
                .get_or_insert_with(|| Instant::now() + armed.delay)
        {
            return Ok(false);
        }
        armed.qmp.execute("system_reset", None)?;
        self.armed = None;
        self.left -= 1;
        self.done.push(written);
        println!(
            "power cut {}, after {} of {} MiB",
            self.done.len(),
            written >> 20,
            self.update_size >> 20
        );
        Ok(true)
    }

    /// What the update had written to the disk at each cut, in bytes.
    pub fn into_done(self) -> Vec<u64> {
        self.done
    }
}

/// Bytes the guest has written to its disk since QEMU started.
fn disk_bytes_written(qmp: &mut Qmp) -> Result<u64> {
    let stats = qmp.execute("query-blockstats", None)?;
    bytes_written(&stats).context("QEMU reports no statistics for the disk")
}

fn bytes_written(stats: &Value) -> Option<u64> {
    stats
        .as_array()?
        .iter()
        .find(|drive| drive["device"] == qemu::DISK_ID)?["stats"]["wr_bytes"]
        .as_u64()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_what_the_disk_has_written() {
        let stats = json!([
            { "device": "pflash1", "stats": { "wr_bytes": 1 } },
            { "device": qemu::DISK_ID, "stats": { "wr_bytes": 4096 } }
        ]);
        assert_eq!(bytes_written(&stats), Some(4096));
        assert_eq!(bytes_written(&json!([])), None);
    }

    #[test]
    fn cuts_no_more_than_asked() -> Result<()> {
        let mut cuts = PowerCuts::new(0, 1);
        cuts.follow("a", true, Path::new("/nonexistent"))?;
        assert!(!cuts.is_armed());
        assert!(!cuts.poll()?);
        Ok(())
    }
}
