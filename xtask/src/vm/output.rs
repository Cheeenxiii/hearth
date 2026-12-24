//! Display outputs of the virtual machine.

use std::fmt;
use std::ops::Sub;
use std::str::FromStr;

use anyhow::{Result, bail};
use serde::Deserialize;

/// Maximum number of virtio-gpu heads the VM is started with.
pub const MAX_OUTPUTS: usize = 2;

/// Mounting of a panel in its enclosure, as named by the kernel `panel orientation`
/// connector property and the `video=<connector>:panel_orientation=` option.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelOrientation {
    Normal,
    UpsideDown,
    LeftSideUp,
    RightSideUp,
}

impl PanelOrientation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::UpsideDown => "upside_down",
            Self::LeftSideUp => "left_side_up",
            Self::RightSideUp => "right_side_up",
        }
    }

    /// Whether the panel is mounted sideways, so its logical size has width and height swapped.
    pub fn is_sideways(self) -> bool {
        matches!(self, Self::LeftSideUp | Self::RightSideUp)
    }

    /// The place on the panel, whose last column and row are `right` and `bottom`, of the
    /// point that the player sees at `(x, y)`.
    pub fn on_panel<T: Sub<Output = T>>(self, (x, y): (T, T), (right, bottom): (T, T)) -> (T, T) {
        match self {
            Self::Normal => (x, y),
            Self::UpsideDown => (right - x, bottom - y),
            Self::LeftSideUp => (y, bottom - x),
            Self::RightSideUp => (right - y, x),
        }
    }
}

impl FromStr for PanelOrientation {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        [
            Self::Normal,
            Self::UpsideDown,
            Self::LeftSideUp,
            Self::RightSideUp,
        ]
        .into_iter()
        .find(|orientation| orientation.as_str() == name)
        .ok_or_else(|| {
            format!(
                "invalid panel orientation `{name}`, expected normal, upside_down, \
                 left_side_up or right_side_up"
            )
        })
    }
}

/// A display mode in physical panel pixels.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(try_from = "String")]
pub struct Mode {
    pub width: u32,
    pub height: u32,
}

impl FromStr for Mode {
    type Err = String;

    /// Parses `<W>x<H>`.
    fn from_str(mode: &str) -> Result<Self, Self::Err> {
        let invalid = || format!("invalid mode `{mode}`, expected <W>x<H>");
        let (width, height) = mode.split_once('x').ok_or_else(invalid)?;
        let width: u32 = width.parse().map_err(|_| invalid())?;
        let height: u32 = height.parse().map_err(|_| invalid())?;
        if width == 0 || height == 0 {
            return Err(invalid());
        }
        Ok(Self { width, height })
    }
}

impl TryFrom<String> for Mode {
    type Error = String;

    fn try_from(mode: String) -> Result<Self, Self::Error> {
        mode.parse()
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

/// A guest output: DRM connector, physical mode, optional panel orientation and whether it
/// is the machine's own panel, which a virtual connector does not tell.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    pub connector: String,
    pub mode: Mode,
    #[serde(default)]
    pub panel_orientation: Option<PanelOrientation>,
    #[serde(default)]
    pub built_in: bool,
}

impl Output {
    /// Size the compositor presents once it has applied the panel orientation.
    pub fn logical_size(&self) -> (u32, u32) {
        let Mode { width, height } = self.mode;
        match self.panel_orientation {
            Some(orientation) if orientation.is_sideways() => (height, width),
            _ => (width, height),
        }
    }
}

impl FromStr for Output {
    type Err = String;

    /// Parses `<connector>=<W>x<H>[:<panel orientation>]`.
    fn from_str(spec: &str) -> Result<Self, Self::Err> {
        let (connector, rest) = spec.split_once('=').ok_or_else(|| {
            format!("invalid output `{spec}`, expected <connector>=<W>x<H>[:<orientation>]")
        })?;
        let (mode, panel_orientation) = match rest.split_once(':') {
            Some((mode, orientation)) => (mode, Some(orientation.parse()?)),
            None => (rest, None),
        };
        Ok(Self {
            connector: connector.to_owned(),
            mode: mode.parse()?,
            panel_orientation,
            built_in: false,
        })
    }
}

impl fmt::Display for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}={}", self.connector, self.mode)?;
        if let Some(orientation) = self.panel_orientation {
            write!(f, ":{}", orientation.as_str())?;
        }
        Ok(())
    }
}

/// Name the guest kernel gives to the virtio-gpu head at `index`.
pub fn connector_name(index: usize) -> String {
    format!("Virtual-{}", index + 1)
}

/// The panel of the machine itself.
pub fn built_in(outputs: &[Output]) -> Option<&Output> {
    outputs.iter().find(|output| output.built_in)
}

/// The external output of a machine that also has a built-in panel, with its index.
pub fn television(outputs: &[Output]) -> Option<(usize, &Output)> {
    if !outputs.iter().any(|output| output.built_in) {
        return None;
    }
    outputs
        .iter()
        .enumerate()
        .find(|(_, output)| !output.built_in)
}

/// The output the compositor makes primary by itself: an external one beside a built-in
/// panel, else the first.
pub fn expected_primary(outputs: &[Output]) -> Option<&Output> {
    television(outputs)
        .map(|(_, output)| output)
        .or(outputs.first())
}

/// Whether the shell leaves `output`, one of `outputs`, on: beside an external display it has
/// never seen, it turns the built-in panel off (`docs/design/multi-screen.md`, "Display
/// modes").
pub fn lit_by_shell(outputs: &[Output], output: &Output) -> bool {
    !output.built_in || outputs.iter().all(|output| output.built_in)
}

/// Checks that between one and [`MAX_OUTPUTS`] outputs are listed in guest connector order.
pub fn validate(outputs: &[Output]) -> Result<()> {
    if outputs.is_empty() || outputs.len() > MAX_OUTPUTS {
        bail!("between 1 and {MAX_OUTPUTS} outputs are supported");
    }
    for (index, output) in outputs.iter().enumerate() {
        let expected = connector_name(index);
        if output.connector != expected {
            bail!(
                "output {} is connector `{}` in the guest, not `{}`",
                index + 1,
                expected,
                output.connector
            );
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn parse(spec: &str) -> Output {
    match spec.parse() {
        Ok(output) => output,
        Err(err) => panic!("{err}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_output_without_orientation() {
        let output = parse("Virtual-1=1280x800");
        assert_eq!(output.connector, "Virtual-1");
        assert_eq!(
            output.mode,
            Mode {
                width: 1280,
                height: 800
            }
        );
        assert_eq!(output.panel_orientation, None);
        assert_eq!(output.logical_size(), (1280, 800));
        assert_eq!(output.to_string(), "Virtual-1=1280x800");
    }

    #[test]
    fn sideways_panels_swap_logical_axes() {
        for (orientation, size) in [
            ("normal", (800, 1280)),
            ("upside_down", (800, 1280)),
            ("left_side_up", (1280, 800)),
            ("right_side_up", (1280, 800)),
        ] {
            let spec = format!("Virtual-1=800x1280:{orientation}");
            let output = parse(&spec);
            assert_eq!(output.logical_size(), size, "{spec}");
            assert_eq!(output.to_string(), spec);
        }
    }

    #[test]
    fn rejects_malformed_specs() {
        for spec in [
            "Virtual-1",
            "Virtual-1=1280",
            "Virtual-1=0x800",
            "Virtual-1=1280x800:90",
            "Virtual-1=1280x800:",
        ] {
            assert!(spec.parse::<Output>().is_err(), "{spec} should be rejected");
        }
    }

    #[test]
    fn validates_output_count_and_connector_order() {
        let first = parse("Virtual-1=1280x800");
        let second = parse("Virtual-2=1024x768");
        assert!(validate(&[first.clone(), second.clone()]).is_ok());
        assert!(validate(&[]).is_err());
        assert!(validate(std::slice::from_ref(&second)).is_err());
        assert!(validate(&[first.clone(), first.clone()]).is_err());
        assert!(validate(&[first, second, parse("Virtual-3=640x480")]).is_err());
    }
}
