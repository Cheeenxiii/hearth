//! The volume of the default sink of the user session, through WirePlumber's
//! `wpctl`.

use std::process::Command;

use anyhow::{Context, Result, ensure};

const DEFAULT_SINK: &str = "@DEFAULT_AUDIO_SINK@";

/// Gives the default sink the volume it had back when dropped.
pub struct SinkVolume {
    before: u32,
}

impl SinkVolume {
    pub fn take() -> Result<Self> {
        Ok(Self { before: read()? })
    }

    pub fn read(&self) -> Result<u32> {
        read()
    }

    /// Sets the volume, in percent.
    pub fn set(&self, percent: u32) -> Result<()> {
        wpctl(&["set-volume", DEFAULT_SINK, &format!("{percent}%")]).map(drop)
    }
}

impl Drop for SinkVolume {
    fn drop(&mut self) {
        if let Err(error) = self.set(self.before) {
            eprintln!("the volume of the default sink is not restored: {error:#}");
        }
    }
}

fn read() -> Result<u32> {
    let answer = wpctl(&["get-volume", DEFAULT_SINK])?;
    parse(&answer).with_context(|| format!("wpctl reports no volume: {answer:?}"))
}

/// The percentage in `Volume: 0.45`, which `[MUTED]` may follow.
fn parse(answer: &str) -> Option<u32> {
    let volume = answer.strip_prefix("Volume: ")?.split_whitespace().next()?;
    let volume: f64 = volume.parse().ok()?;
    Some((volume * 100.0).round() as u32)
}

fn wpctl(args: &[&str]) -> Result<String> {
    let output = Command::new("wpctl")
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .context("cannot run wpctl")?;
    ensure!(
        output.status.success(),
        "wpctl {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_volume_is_read_in_percent() {
        assert_eq!(parse("Volume: 0.45\n"), Some(45));
        assert_eq!(parse("Volume: 1.00 [MUTED]\n"), Some(100));
        assert_eq!(parse("Translate ID error"), None);
    }
}
