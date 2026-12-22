//! The brightness of the console's panel (`docs/design/feedback.md`,
//! "Brightness"): read under `/sys/class/backlight`, written by logind for
//! the player's session, and restored at boot by
//! `systemd-backlight@.service`.

use std::fs;
use std::io;
use std::path::Path;
use std::str::FromStr;

use tracing::error;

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
    /// One that cannot be read is an error only when there is no other.
    fn find(class: &Path) -> io::Result<Option<Self>> {
        let entries = match fs::read_dir(class) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut found: Vec<(usize, Self)> = Vec::new();
        let mut unreadable = None;
        for entry in entries {
            let device = entry?.path();
            match Self::read(&device) {
                Ok((rank, backlight)) => found.push((rank, backlight)),
                Err(error) => unreadable = Some(error),
            }
        }
        found.sort_by(|(rank, one), (other_rank, other)| {
            (rank, &one.name).cmp(&(other_rank, &other.name))
        });
        match (found.into_iter().next(), unreadable) {
            (Some((_, backlight)), _) => Ok(Some(backlight)),
            (None, Some(error)) => Err(error),
            (None, None) => Ok(None),
        }
    }

    /// The backlight at `device`, and the place of its kind in [`TYPES`].
    fn read(device: &Path) -> io::Result<(usize, Self)> {
        let kind: String = read(&device.join("type"))?;
        let rank = TYPES.iter().position(|&known| known == kind);
        let backlight = Self {
            name: device
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            raw: read(&device.join("brightness"))?,
            maximum: read(&device.join("max_brightness"))?,
        };
        Ok((rank.unwrap_or(TYPES.len()), backlight))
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

/// What the state machine asks of the backlight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrightnessCommand {
    /// Reports the brightness: the kernel does not tell of every change, nor
    /// has it always found the backlight when the shell starts.
    Read,
    /// In percent.
    Set(u8),
}

/// The panel's brightness as it was last read or set.
#[derive(Debug, Default)]
struct Panel {
    backlight: Option<Backlight>,
    percent: Option<u8>,
}

impl Panel {
    /// Takes in what the kernel says. The percentage asked for stays while
    /// its raw value does: that value is coarser on some panels, and the
    /// next step starts from the percentage.
    fn read(&mut self, found: Option<Backlight>) {
        if found != self.backlight {
            self.percent = found.as_ref().map(Backlight::percent);
            self.backlight = found;
        }
    }

    async fn set(&mut self, percent: u8) -> zbus::Result<()> {
        if let Some(backlight) = &mut self.backlight {
            let raw = backlight.raw_of(percent);
            logind::set_backlight(&backlight.name, raw).await?;
            backlight.raw = raw;
            self.percent = Some(percent);
        }
        Ok(())
    }
}

/// Reports the brightness of the panel, then serves `commands` until their
/// channel closes, and reports the brightness after each; none on a console
/// without a backlight.
pub async fn serve(commands: async_channel::Receiver<BrightnessCommand>, report: impl Fn(Input)) {
    let mut panel = Panel::default();
    let mut command = BrightnessCommand::Read;
    let mut unreadable = false;
    loop {
        match command {
            BrightnessCommand::Read => {
                match blocking::unblock(|| Backlight::find(Path::new(CLASS_DIR))).await {
                    Ok(found) => {
                        unreadable = false;
                        panel.read(found);
                    }
                    Err(error) => {
                        if !std::mem::replace(&mut unreadable, true) {
                            error!(%error, "cannot read the backlight");
                        }
                    }
                }
            }
            BrightnessCommand::Set(percent) => {
                if let Err(error) = panel.set(percent).await {
                    error!(%error, "cannot change the brightness");
                }
            }
        }
        report(Input::Brightness(panel.percent));
        command = match commands.recv().await {
            Ok(command) => command,
            Err(_) => return,
        };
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
        fs::create_dir(class.path().join("broken"))?;
        assert!(Backlight::find(class.path()).is_err());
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
    fn a_percentage_set_stays_until_the_kernel_tells_another_level() {
        let coarse = |raw| Backlight {
            name: "acpi_video0".into(),
            raw,
            maximum: 15,
        };
        let mut panel = Panel {
            backlight: Some(coarse(4)),
            percent: Some(50),
        };
        panel.read(Some(coarse(4)));
        assert_eq!(panel.percent, Some(50));
        panel.read(Some(coarse(15)));
        assert_eq!(panel.percent, Some(100));
        panel.read(None);
        assert_eq!(panel.percent, None);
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
