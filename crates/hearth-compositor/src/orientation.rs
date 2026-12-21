//! Panel orientation, as the kernel reports it on a DRM connector.
//!
//! The kernel exposes the mounting of built-in panels through the connector
//! property `panel orientation` (drm_connector.c, quirks in
//! drm_panel_orientation_quirks.c). The compositor turns it into the output
//! transform before any client connects, so the first frame is already
//! upright. The mapping matches Mutter and KWin: a panel whose right side is
//! up is corrected by a 270 degree `wl_output` transform.

use std::fmt;
use std::str::FromStr;

use smithay::utils::Transform;

/// How a panel is mounted relative to the device's natural orientation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PanelOrientation {
    #[default]
    Normal,
    UpsideDown,
    LeftSideUp,
    RightSideUp,
}

impl PanelOrientation {
    /// Parses the enum value names of the DRM `panel orientation` property.
    pub fn from_drm_name(name: &str) -> Option<PanelOrientation> {
        match name {
            "Normal" => Some(PanelOrientation::Normal),
            "Upside Down" => Some(PanelOrientation::UpsideDown),
            "Left Side Up" => Some(PanelOrientation::LeftSideUp),
            "Right Side Up" => Some(PanelOrientation::RightSideUp),
            _ => None,
        }
    }

    /// The output transform that shows content upright on this panel.
    pub fn transform(self) -> Transform {
        match self {
            PanelOrientation::Normal => Transform::Normal,
            PanelOrientation::UpsideDown => Transform::_180,
            PanelOrientation::LeftSideUp => Transform::_90,
            PanelOrientation::RightSideUp => Transform::_270,
        }
    }
}

/// Command-line spelling: `normal`, `upside-down`, `left-side-up`, `right-side-up`.
impl FromStr for PanelOrientation {
    type Err = UnknownOrientation;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "normal" => Ok(PanelOrientation::Normal),
            "upside-down" => Ok(PanelOrientation::UpsideDown),
            "left-side-up" => Ok(PanelOrientation::LeftSideUp),
            "right-side-up" => Ok(PanelOrientation::RightSideUp),
            _ => Err(UnknownOrientation(s.to_owned())),
        }
    }
}

impl fmt::Display for PanelOrientation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PanelOrientation::Normal => "normal",
            PanelOrientation::UpsideDown => "upside-down",
            PanelOrientation::LeftSideUp => "left-side-up",
            PanelOrientation::RightSideUp => "right-side-up",
        })
    }
}

#[derive(Debug, thiserror::Error)]
#[error(
    "unknown panel orientation `{0}` (expected normal, upside-down, left-side-up or right-side-up)"
)]
pub struct UnknownOrientation(String);

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::utils::{Physical, Size};

    #[test]
    fn drm_names_round_trip_through_the_command_line_spelling() {
        for name in ["Normal", "Upside Down", "Left Side Up", "Right Side Up"] {
            let orientation = PanelOrientation::from_drm_name(name);
            assert!(orientation.is_some(), "{name}");
            let spelled = orientation.map(|o| o.to_string()).unwrap_or_default();
            assert_eq!(spelled.parse::<PanelOrientation>().ok(), orientation);
        }
        assert_eq!(PanelOrientation::from_drm_name("Sideways"), None);
    }

    #[test]
    fn portrait_panels_become_landscape() {
        for orientation in [PanelOrientation::LeftSideUp, PanelOrientation::RightSideUp] {
            let size = orientation
                .transform()
                .transform_size(Size::<i32, Physical>::from((800, 1280)));
            assert_eq!((size.w, size.h), (1280, 800));
        }
    }
}
