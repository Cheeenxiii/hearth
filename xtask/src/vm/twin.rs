//! Hardware twins: test descriptions of real machines, read from `tests/twins/<name>.toml`.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

use super::output::{self, Output};

/// Directory of the twin files, relative to the repository root.
pub const TWINS_DIR: &str = "tests/twins";

/// Everything the guest software sees of one machine.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Twin {
    pub description: String,
    pub dmi: Option<Dmi>,
    /// CPU model and properties, as QEMU names them.
    pub cpu: Option<String>,
    /// Controllers built into the machine.
    #[serde(default)]
    pub controllers: u32,
    /// Whether the built-in panel is a touch screen.
    #[serde(default)]
    pub touch_screen: bool,
    /// Whether the driver of the graphics card loads after the initrd, and slowly.
    #[serde(default)]
    pub late_graphics: bool,
    pub outputs: Vec<Output>,
}

/// Machine identity, exposed to the guest as SMBIOS system and baseboard information.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dmi {
    pub sys_vendor: String,
    pub product_name: String,
    pub product_version: String,
    pub board_vendor: String,
    pub board_name: String,
}

impl Twin {
    /// Reads and validates the twin `name` from `dir`.
    pub fn load(dir: &Path, name: &str) -> Result<Self> {
        let valid_name = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !valid_name {
            bail!("invalid twin name `{name}`");
        }
        let path = dir.join(format!("{name}.toml"));
        if !path.is_file() {
            bail!(
                "unknown twin `{name}`; available twins: {}",
                available(dir).join(", ")
            );
        }
        let text = fs::read_to_string(&path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        Self::parse(&text).with_context(|| format!("invalid twin {}", path.display()))
    }

    fn parse(text: &str) -> Result<Self> {
        let twin: Self = toml::from_str(text)?;
        output::validate(&twin.outputs)?;
        ensure!(
            !twin.touch_screen || output::built_in(&twin.outputs).is_some(),
            "a touch screen needs a built-in panel"
        );
        ensure!(
            !twin.late_graphics || twin.outputs.len() == 1,
            "the card with a late driver has one output"
        );
        Ok(twin)
    }
}

/// Names of the twins in `dir`, sorted.
fn available(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension()? != "toml" {
                return None;
            }
            Some(path.file_stem()?.to_string_lossy().into_owned())
        })
        .collect();
    names.sort();
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo_root;
    use crate::vm::output::PanelOrientation;

    fn twins_dir() -> std::path::PathBuf {
        repo_root().join(TWINS_DIR)
    }

    #[test]
    fn every_twin_in_the_repository_is_valid() {
        let names = available(&twins_dir());
        assert!(!names.is_empty(), "no twins found in {TWINS_DIR}");
        for name in names {
            if let Err(err) = Twin::load(&twins_dir(), &name) {
                panic!("{err:#}");
            }
        }
    }

    #[test]
    fn steam_deck_lcd_is_a_sideways_portrait_panel() {
        let twin = match Twin::load(&twins_dir(), "steam-deck-lcd") {
            Ok(twin) => twin,
            Err(err) => panic!("{err:#}"),
        };
        assert_eq!(
            twin.dmi.as_ref().map(|dmi| dmi.product_name.as_str()),
            Some("Jupiter")
        );
        let [panel] = twin.outputs.as_slice() else {
            panic!("expected one output, got {:?}", twin.outputs);
        };
        assert_eq!(panel.panel_orientation, Some(PanelOrientation::RightSideUp));
        assert_eq!(panel.logical_size(), (1280, 800));
    }

    #[test]
    fn parses_twin_without_dmi() {
        let twin = match Twin::parse(
            "description = \"TV\"\n\
             [[outputs]]\n\
             connector = \"Virtual-1\"\n\
             mode = \"1920x1080\"\n",
        ) {
            Ok(twin) => twin,
            Err(err) => panic!("{err:#}"),
        };
        assert_eq!(twin.description, "TV");
        assert_eq!(twin.dmi, None);
        assert_eq!(twin.outputs[0].to_string(), "Virtual-1=1920x1080");
    }

    #[test]
    fn a_card_with_a_late_driver_has_one_output() {
        let output = |number| {
            format!("[[outputs]]\nconnector = \"Virtual-{number}\"\nmode = \"1920x1080\"\n")
        };
        let twin = format!("description = \"PC\"\nlate_graphics = true\n{}", output(1));
        assert!(Twin::parse(&twin).is_ok_and(|twin| twin.late_graphics));
        assert!(Twin::parse(&(twin + &output(2))).is_err());
    }

    #[test]
    fn rejects_invalid_twins() {
        for text in [
            // Unknown field.
            "description = \"x\"\nscreens = 1\n[[outputs]]\nconnector = \"Virtual-1\"\nmode = \"1x1\"\n",
            // Bad mode.
            "description = \"x\"\n[[outputs]]\nconnector = \"Virtual-1\"\nmode = \"1080p\"\n",
            // Unknown orientation.
            "description = \"x\"\n[[outputs]]\nconnector = \"Virtual-1\"\nmode = \"1x1\"\n\
             panel_orientation = \"90\"\n",
            // Connector out of guest order.
            "description = \"x\"\n[[outputs]]\nconnector = \"Virtual-2\"\nmode = \"1x1\"\n",
            // Incomplete DMI.
            "description = \"x\"\n[dmi]\nsys_vendor = \"Valve\"\n\
             [[outputs]]\nconnector = \"Virtual-1\"\nmode = \"1x1\"\n",
            // A touch screen on no panel of its own.
            "description = \"x\"\ntouch_screen = true\n\
             [[outputs]]\nconnector = \"Virtual-1\"\nmode = \"1x1\"\n",
            // No outputs.
            "description = \"x\"\noutputs = []\n",
        ] {
            assert!(Twin::parse(text).is_err(), "accepted:\n{text}");
        }
    }

    #[test]
    fn rejects_unknown_and_malformed_names() {
        assert!(Twin::load(&twins_dir(), "no-such-machine").is_err());
        assert!(Twin::load(&twins_dir(), "../Cargo").is_err());
        assert!(Twin::load(&twins_dir(), "").is_err());
    }
}
