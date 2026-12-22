//! The brightness of the console's panel (`docs/design/feedback.md`,
//! "Brightness"): read under `/sys/class/backlight`, written by logind for
//! the player's session, and restored at boot by
//! `systemd-backlight@.service`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use tracing::{error, info};

use crate::logind;
use crate::state::Input;

pub const CLASS_DIR: &str = "/sys/class/backlight";

/// The kinds of backlight, the one the kernel prefers first: the others may
/// drive the same panel through a lower layer
/// (`Documentation/ABI/stable/sysfs-class-backlight`).
const TYPES: [&str; 3] = ["firmware", "platform", "raw"];

#[derive(Debug, Clone, PartialEq, Eq)]
struct Backlight {
    name: String,
    raw: u32,
    maximum: u32,
}

impl Backlight {
    /// The backlight of the panel among those in `class`; none without one.
    fn find(class: &Path) -> io::Result<Option<Self>> {
        let entries = match fs::read_dir(class) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut found: Vec<(usize, PathBuf)> = Vec::new();
        for entry in entries {
            let device = entry?.path();
            let kind: String = read(&device.join("type"))?;
            let rank = TYPES.iter().position(|&known| known == kind);
            found.push((rank.unwrap_or(TYPES.len()), device));
        }
        let Some((_, device)) = found.into_iter().min() else {
            return Ok(None);
        };
        Ok(Some(Self {
            name: device
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            raw: read(&device.join("brightness"))?,
            maximum: read(&device.join("max_brightness"))?,
        }))
    }

    /// The square of the percentage is the share of the maximum, so that
    /// equal steps look equal.
    fn percent(&self) -> u8 {
        let share = f64::from(self.raw) / f64::from(self.maximum.max(1));
        (share.sqrt().clamp(0.0, 1.0) * 100.0).round() as u8
    }

    /// Never 0, which may turn the panel off.
    fn raw_of(&self, percent: u8) -> u32 {
        let share = (f64::from(percent) / 100.0).powi(2);
        ((f64::from(self.maximum) * share).round() as u32).max(1)
    }
}

fn read<T: FromStr>(file: &Path) -> io::Result<T> {
    fs::read_to_string(file)?
        .trim()
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, file.display().to_string()))
}

/// Reports the brightness of the panel, then changes it as `requests` ask,
/// in percent, and reports each change made. A console without a backlight
/// reports nothing.
pub async fn serve(requests: async_channel::Receiver<u8>, report: impl Fn(Input)) {
    let backlight = match blocking::unblock(|| Backlight::find(Path::new(CLASS_DIR))).await {
        Ok(Some(backlight)) => backlight,
        Ok(None) => {
            info!("no backlight");
            return;
        }
        Err(error) => {
            error!(%error, "cannot read the backlight");
            return;
        }
    };
    report(Input::Brightness(Some(backlight.percent())));
    while let Ok(percent) = requests.recv().await {
        match logind::set_backlight(&backlight.name, backlight.raw_of(percent)).await {
            // The percentage asked for, not the one of the raw value, which is
            // coarser on some panels: the next step starts from it.
            Ok(()) => report(Input::Brightness(Some(percent))),
            Err(error) => error!(%error, "cannot change the brightness"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(class: &Path, name: &str, kind: &str, raw: u32, maximum: u32) -> io::Result<()> {
        let device = class.join(name);
        fs::create_dir(&device)?;
        fs::write(device.join("type"), format!("{kind}\n"))?;
        fs::write(device.join("brightness"), format!("{raw}\n"))?;
        fs::write(device.join("max_brightness"), format!("{maximum}\n"))
    }

    #[test]
    fn the_kernels_preferred_backlight_is_the_panels() -> io::Result<()> {
        let class = tempfile::tempdir()?;
        assert_eq!(Backlight::find(class.path())?, None);
        assert_eq!(Backlight::find(&class.path().join("missing"))?, None);
        device(class.path(), "amdgpu_bl0", "raw", 100, 400)?;
        device(class.path(), "acpi_video0", "firmware", 5, 15)?;
        let found = Backlight::find(class.path())?;
        assert_eq!(
            found.map(|found| found.name).as_deref(),
            Some("acpi_video0")
        );
        Ok(())
    }

    #[test]
    fn the_scale_is_square_and_never_reaches_zero() {
        let backlight = Backlight {
            name: "amdgpu_bl0".into(),
            raw: 16_384,
            maximum: 65_535,
        };
        assert_eq!(backlight.percent(), 50);
        assert_eq!(backlight.raw_of(100), 65_535);
        assert_eq!(backlight.raw_of(50), 16_384);
        let coarse = Backlight {
            maximum: 15,
            ..backlight
        };
        assert_eq!(coarse.raw_of(5), 1);
    }
}
