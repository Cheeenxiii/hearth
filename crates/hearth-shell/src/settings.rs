//! The console-wide settings: those the shell applies to games, and those
//! of its own interface; and the file that keeps them.

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::Path;

use hearth_games::PictureSettings;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use tracing::warn;

use crate::state::{Key, Memory, Mode};

/// Settings every game starts with, and the interface's.
///
/// The defaults are the ones `docs/design/content.md` and
/// `docs/design/design-system.md` specify for a new console.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Settings {
    pub picture: PictureSettings,
    /// Whether games may make controllers vibrate.
    pub vibration: bool,
    /// The "Interface size" setting.
    pub ui_scale: UiScale,
    /// Which screens are on beside each external display.
    pub displays: Memory,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            picture: PictureSettings::default(),
            vibration: true,
            ui_scale: UiScale::Standard,
            displays: Memory::new(),
        }
    }
}

/// The settings file: what the interface lets the player change so far. The
/// other settings keep their defaults, and are not written. What a newer
/// version wrote is ignored, and gone at the next change.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Stored {
    /// Each read on its own, so that one this version cannot read does not
    /// take the others with it.
    displays: Vec<toml::Value>,
}

#[derive(Serialize, Deserialize)]
struct StoredDisplay {
    mode: Mode,
    #[serde(flatten)]
    key: Key,
}

impl Settings {
    /// The settings kept in `file`. The defaults replace a file that cannot
    /// be read: the console must start.
    pub fn load(file: &Path) -> Self {
        let stored = match fs::read_to_string(file) {
            Ok(text) => toml::from_str(&text).unwrap_or_else(|error| {
                warn!(file = %file.display(), %error, "the settings are damaged: using the defaults");
                Stored::default()
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Stored::default(),
            Err(error) => {
                warn!(file = %file.display(), %error, "cannot read the settings: using the defaults");
                Stored::default()
            }
        };
        Self {
            displays: stored
                .displays
                .into_iter()
                .filter_map(|display| match display.try_into::<StoredDisplay>() {
                    Ok(display) => Some((display.key, display.mode)),
                    Err(error) => {
                        warn!(file = %file.display(), %error, "a remembered display is ignored");
                        None
                    }
                })
                .collect(),
            ..Self::default()
        }
    }

    /// Replaces `file` in one step, so that a power cut leaves the settings
    /// from before or after.
    pub fn store(&self, file: &Path) -> io::Result<()> {
        let stored = Stored {
            displays: self
                .displays
                .iter()
                .map(|(key, mode)| {
                    toml::Value::try_from(StoredDisplay {
                        mode: *mode,
                        key: key.clone(),
                    })
                })
                .collect::<Result<_, _>>()
                .map_err(io::Error::other)?,
        };
        let text = toml::to_string(&stored).map_err(io::Error::other)?;
        let dir = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let mut new = NamedTempFile::new_in(dir)?;
        new.write_all(text.as_bytes())?;
        new.as_file().sync_all()?;
        new.persist(file)?;
        File::open(dir)?.sync_all()
    }
}

/// The steps of "Interface size", each a factor on every size of the
/// interface (`docs/design/design-system.md`, "Sizes").
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UiScale {
    Standard,
    Large,
    Larger,
}

impl UiScale {
    pub fn factor(self) -> f64 {
        match self {
            Self::Standard => 1.0,
            Self::Large => 1.15,
            Self::Larger => 1.3,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Identity;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn stored_settings_come_back() -> TestResult {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("settings.toml");
        let mut settings = Settings::load(&file);
        assert_eq!(settings, Settings::default(), "a new console");

        settings.displays = vec![
            (
                Key::Identity(Identity {
                    make: "Samsung".into(),
                    model: "S90".into(),
                    serial: String::new(),
                }),
                Mode::Both,
            ),
            (Key::Connector("HDMI-A-1".into()), Mode::ThisScreen),
        ];
        settings.store(&file)?;
        assert_eq!(Settings::load(&file), settings);

        settings.displays.pop();
        settings.store(&file)?;
        assert_eq!(Settings::load(&file), settings);
        assert_eq!(fs::read_dir(dir.path())?.count(), 1, "no file is left over");
        Ok(())
    }

    #[test]
    fn the_file_reads_as_written_here() -> TestResult {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("settings.toml");
        fs::write(
            &file,
            r#"
later = "a setting of a newer version"

[[displays]]
mode = "external"
connector = "DP-2"

[[displays]]
mode = "a mode of a newer version"
connector = "DP-3"

[[displays]]
mode = "both"
identity = { make = "Samsung", model = "S90", serial = "7" }
"#,
        )?;
        assert_eq!(
            Settings::load(&file).displays,
            [
                (Key::Connector("DP-2".into()), Mode::External),
                (
                    Key::Identity(Identity {
                        make: "Samsung".into(),
                        model: "S90".into(),
                        serial: "7".into(),
                    }),
                    Mode::Both
                ),
            ]
        );
        Ok(())
    }

    #[test]
    fn damaged_settings_give_way_to_the_defaults() -> TestResult {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("settings.toml");
        fs::write(&file, "displays = 3")?;
        assert_eq!(Settings::load(&file), Settings::default());
        Ok(())
    }
}
