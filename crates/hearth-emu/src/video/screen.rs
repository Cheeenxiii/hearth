//! The output the game is shown on, as far as the picture depends on it.

use wayland_client::protocol::wl_output::{Subpixel as WlSubpixel, Transform};

/// Connector name prefixes of panels built into the device, as the kernel
/// names them.
const BUILT_IN_CONNECTORS: [&str; 3] = ["eDP", "DSI", "LVDS"];

/// Pixel pitches, in millimetres, that a display can have. An output that
/// reports another one has no usable physical size: televisions often
/// report a coarse size, or zero.
const PITCH_RANGE_MM: std::ops::RangeInclusive<f32> = 0.05..=2.0;

/// Where a screen sits relative to its viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    /// A panel of the device, seen from arm's length.
    BuiltIn,
    External,
}

/// How the colour stripes of a pixel are laid out in the orientation the
/// picture is shown in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subpixel {
    /// Not reported, or not a stripe layout the picture can align to.
    Unknown,
    HorizontalRgb,
    HorizontalBgr,
}

/// What the compositor reports about one output.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OutputGeometry {
    /// The connector name (`wl_output` version 4).
    pub name: Option<String>,
    /// The panel's size in millimetres, in its native orientation.
    pub physical_mm: (i32, i32),
    pub subpixel: Option<WlSubpixel>,
    pub transform: Option<Transform>,
    /// The current mode, in the panel's native orientation.
    pub mode: Option<(i32, i32)>,
}

/// The output as the picture sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub panel: Panel,
    /// Distance between pixel centres, in millimetres, when the output's
    /// physical size gives a plausible one.
    pub pitch_mm: Option<f32>,
    pub subpixel: Subpixel,
}

impl Screen {
    /// An output nothing is known about: an external display of unknown
    /// size and subpixel order.
    pub const UNKNOWN: Screen = Screen {
        panel: Panel::External,
        pitch_mm: None,
        subpixel: Subpixel::Unknown,
    };

    pub fn from_output(output: &OutputGeometry) -> Screen {
        let panel = match output.name.as_deref() {
            Some(name)
                if BUILT_IN_CONNECTORS
                    .iter()
                    .any(|kind| name.starts_with(kind)) =>
            {
                Panel::BuiltIn
            }
            _ => Panel::External,
        };
        Screen {
            panel,
            pitch_mm: pitch(output),
            subpixel: displayed_subpixel(
                output.subpixel.unwrap_or(WlSubpixel::Unknown),
                output.transform.unwrap_or(Transform::Normal),
            ),
        }
    }
}

fn pitch(output: &OutputGeometry) -> Option<f32> {
    let ((width_mm, _), (width_px, _)) = (output.physical_mm, output.mode?);
    if width_mm <= 0 || width_px <= 0 {
        return None;
    }
    let pitch = width_mm as f32 / width_px as f32;
    PITCH_RANGE_MM.contains(&pitch).then_some(pitch)
}

/// The panel's subpixel order, turned by the output's transform into the
/// orientation the picture is shown in: a quarter turn makes stripes
/// vertical, and a mirror or a half turn reverses their order.
fn displayed_subpixel(native: WlSubpixel, transform: Transform) -> Subpixel {
    let (upright, reversed) = match transform {
        Transform::Normal => (true, false),
        Transform::_180 => (true, true),
        Transform::Flipped => (true, true),
        Transform::Flipped180 => (true, false),
        _ => (false, false),
    };
    match (native, upright, reversed) {
        (WlSubpixel::HorizontalRgb, true, false) | (WlSubpixel::HorizontalBgr, true, true) => {
            Subpixel::HorizontalRgb
        }
        (WlSubpixel::HorizontalBgr, true, false) | (WlSubpixel::HorizontalRgb, true, true) => {
            Subpixel::HorizontalBgr
        }
        _ => Subpixel::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(name: &str) -> OutputGeometry {
        OutputGeometry {
            name: Some(name.to_owned()),
            physical_mm: (216, 135),
            subpixel: Some(WlSubpixel::HorizontalRgb),
            transform: Some(Transform::Normal),
            mode: Some((1280, 800)),
        }
    }

    #[test]
    fn connectors_of_built_in_panels_are_recognised() {
        for name in ["eDP-1", "DSI-1", "LVDS-2"] {
            assert_eq!(Screen::from_output(&output(name)).panel, Panel::BuiltIn);
        }
        for name in ["HDMI-A-1", "DP-3", "Virtual-1", ""] {
            assert_eq!(Screen::from_output(&output(name)).panel, Panel::External);
        }
    }

    #[test]
    fn an_output_without_a_name_is_external() {
        let output = OutputGeometry {
            name: None,
            ..output("eDP-1")
        };
        assert_eq!(Screen::from_output(&output).panel, Panel::External);
    }

    #[test]
    fn the_pitch_is_the_size_over_the_mode() {
        let pitch = Screen::from_output(&output("eDP-1")).pitch_mm;
        assert!(
            (pitch.unwrap_or_default() - 0.16875).abs() < 1e-6,
            "{pitch:?}"
        );
    }

    #[test]
    fn an_implausible_size_gives_no_pitch() {
        for physical_mm in [(0, 0), (-1, 5), (30, 20), (6000, 3000)] {
            let output = OutputGeometry {
                physical_mm,
                ..output("HDMI-A-1")
            };
            assert_eq!(
                Screen::from_output(&output).pitch_mm,
                None,
                "{physical_mm:?}"
            );
        }
        let without_mode = OutputGeometry {
            mode: None,
            ..output("eDP-1")
        };
        assert_eq!(Screen::from_output(&without_mode).pitch_mm, None);
    }

    #[test]
    fn the_pitch_range_includes_its_ends() {
        for (width_mm, expected) in [(64, Some(0.05)), (2560, Some(2.0))] {
            let output = OutputGeometry {
                physical_mm: (width_mm, 1),
                ..output("eDP-1")
            };
            assert_eq!(Screen::from_output(&output).pitch_mm, expected);
        }
    }

    #[test]
    fn the_subpixel_order_is_turned_by_the_transform() {
        let cases = [
            (
                WlSubpixel::HorizontalRgb,
                Transform::Normal,
                Subpixel::HorizontalRgb,
            ),
            (
                WlSubpixel::HorizontalBgr,
                Transform::Normal,
                Subpixel::HorizontalBgr,
            ),
            (
                WlSubpixel::HorizontalRgb,
                Transform::_180,
                Subpixel::HorizontalBgr,
            ),
            (
                WlSubpixel::HorizontalBgr,
                Transform::Flipped,
                Subpixel::HorizontalRgb,
            ),
            (
                WlSubpixel::HorizontalRgb,
                Transform::Flipped180,
                Subpixel::HorizontalRgb,
            ),
            (WlSubpixel::HorizontalRgb, Transform::_90, Subpixel::Unknown),
            (
                WlSubpixel::HorizontalRgb,
                Transform::_270,
                Subpixel::Unknown,
            ),
            (
                WlSubpixel::HorizontalRgb,
                Transform::Flipped90,
                Subpixel::Unknown,
            ),
            (
                WlSubpixel::VerticalRgb,
                Transform::Normal,
                Subpixel::Unknown,
            ),
            (WlSubpixel::None, Transform::Normal, Subpixel::Unknown),
            (WlSubpixel::Unknown, Transform::Normal, Subpixel::Unknown),
        ];
        for (native, transform, expected) in cases {
            assert_eq!(
                displayed_subpixel(native, transform),
                expected,
                "{native:?} {transform:?}"
            );
        }
    }
}
