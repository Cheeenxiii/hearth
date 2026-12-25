//! The vendored Phosphor icons, as the path data the view fills.
//!
//! Each icon is one SVG path in a 256-unit view box (`assets/phosphor/`). The
//! files are embedded at build time; the view draws the path itself, in the
//! colour of the text beside it, so no image is decoded and tinted.

use crate::svg::attribute;

/// Phosphor names and their files, in the style that
/// `docs/design/design-system.md` gives each: fill, or bold for a glyph that
/// is only lines. An icon in both styles names its other one.
const ICONS: [(&str, &str); 58] = [
    (
        "airplane",
        include_str!("../assets/phosphor/airplane-fill.svg"),
    ),
    (
        "arrow-clockwise",
        include_str!("../assets/phosphor/arrow-clockwise-bold.svg"),
    ),
    (
        "arrow-fat-line-up",
        include_str!("../assets/phosphor/arrow-fat-line-up-fill.svg"),
    ),
    (
        "arrow-fat-up",
        include_str!("../assets/phosphor/arrow-fat-up-fill.svg"),
    ),
    (
        "arrow-fat-up-bold",
        include_str!("../assets/phosphor/arrow-fat-up-bold.svg"),
    ),
    (
        "backspace",
        include_str!("../assets/phosphor/backspace-fill.svg"),
    ),
    (
        "battery-charging",
        include_str!("../assets/phosphor/battery-charging-fill.svg"),
    ),
    (
        "battery-empty",
        include_str!("../assets/phosphor/battery-empty-fill.svg"),
    ),
    (
        "battery-full",
        include_str!("../assets/phosphor/battery-full-fill.svg"),
    ),
    (
        "battery-high",
        include_str!("../assets/phosphor/battery-high-fill.svg"),
    ),
    (
        "battery-low",
        include_str!("../assets/phosphor/battery-low-fill.svg"),
    ),
    (
        "battery-medium",
        include_str!("../assets/phosphor/battery-medium-fill.svg"),
    ),
    ("camera", include_str!("../assets/phosphor/camera-fill.svg")),
    (
        "caret-left",
        include_str!("../assets/phosphor/caret-left-bold.svg"),
    ),
    (
        "caret-left-fill",
        include_str!("../assets/phosphor/caret-left-fill.svg"),
    ),
    (
        "caret-right",
        include_str!("../assets/phosphor/caret-right-bold.svg"),
    ),
    ("check", include_str!("../assets/phosphor/check-bold.svg")),
    (
        "caret-right-fill",
        include_str!("../assets/phosphor/caret-right-fill.svg"),
    ),
    (
        "circle-notch",
        include_str!("../assets/phosphor/circle-notch-bold.svg"),
    ),
    (
        "device-tablet",
        include_str!("../assets/phosphor/device-tablet-fill.svg"),
    ),
    (
        "devices",
        include_str!("../assets/phosphor/devices-fill.svg"),
    ),
    ("disc", include_str!("../assets/phosphor/disc-fill.svg")),
    (
        "dots-three",
        include_str!("../assets/phosphor/dots-three-bold.svg"),
    ),
    (
        "download-simple",
        include_str!("../assets/phosphor/download-simple-bold.svg"),
    ),
    ("eye", include_str!("../assets/phosphor/eye-fill.svg")),
    (
        "eye-slash",
        include_str!("../assets/phosphor/eye-slash-fill.svg"),
    ),
    (
        "film-strip",
        include_str!("../assets/phosphor/film-strip-fill.svg"),
    ),
    (
        "game-controller",
        include_str!("../assets/phosphor/game-controller-fill.svg"),
    ),
    (
        "gear-six",
        include_str!("../assets/phosphor/gear-six-fill.svg"),
    ),
    ("globe", include_str!("../assets/phosphor/globe-bold.svg")),
    (
        "hard-drive",
        include_str!("../assets/phosphor/hard-drive-fill.svg"),
    ),
    (
        "headphones",
        include_str!("../assets/phosphor/headphones-fill.svg"),
    ),
    ("info", include_str!("../assets/phosphor/info-fill.svg")),
    ("images", include_str!("../assets/phosphor/images-fill.svg")),
    (
        "keyboard",
        include_str!("../assets/phosphor/keyboard-fill.svg"),
    ),
    (
        "lock-simple",
        include_str!("../assets/phosphor/lock-simple-fill.svg"),
    ),
    (
        "monitor",
        include_str!("../assets/phosphor/monitor-fill.svg"),
    ),
    ("moon", include_str!("../assets/phosphor/moon-fill.svg")),
    (
        "network",
        include_str!("../assets/phosphor/network-fill.svg"),
    ),
    ("play", include_str!("../assets/phosphor/play-fill.svg")),
    ("pause", include_str!("../assets/phosphor/pause-fill.svg")),
    (
        "pencil-simple",
        include_str!("../assets/phosphor/pencil-simple-fill.svg"),
    ),
    ("plus", include_str!("../assets/phosphor/plus-bold.svg")),
    ("power", include_str!("../assets/phosphor/power-bold.svg")),
    (
        "speaker-high",
        include_str!("../assets/phosphor/speaker-high-fill.svg"),
    ),
    (
        "speaker-x",
        include_str!("../assets/phosphor/speaker-x-fill.svg"),
    ),
    (
        "squares-four",
        include_str!("../assets/phosphor/squares-four-fill.svg"),
    ),
    ("sun", include_str!("../assets/phosphor/sun-fill.svg")),
    ("trash", include_str!("../assets/phosphor/trash-fill.svg")),
    ("usb", include_str!("../assets/phosphor/usb-fill.svg")),
    ("user", include_str!("../assets/phosphor/user-fill.svg")),
    (
        "warning",
        include_str!("../assets/phosphor/warning-fill.svg"),
    ),
    (
        "warning-circle",
        include_str!("../assets/phosphor/warning-circle-fill.svg"),
    ),
    (
        "wifi-high",
        include_str!("../assets/phosphor/wifi-high-bold.svg"),
    ),
    (
        "wifi-low",
        include_str!("../assets/phosphor/wifi-low-bold.svg"),
    ),
    (
        "wifi-medium",
        include_str!("../assets/phosphor/wifi-medium-bold.svg"),
    ),
    (
        "wifi-none",
        include_str!("../assets/phosphor/wifi-none-bold.svg"),
    ),
    ("x", include_str!("../assets/phosphor/x-bold.svg")),
];

/// The side of every icon's square view box, whose origin is its top left.
pub const VIEW_BOX_SIZE: i32 = 256;

/// The SVG path data of the icon called `name`.
pub fn path(name: &str) -> Option<&'static str> {
    let (_, svg) = ICONS.iter().find(|(icon, _)| *icon == name)?;
    attribute(svg, "d")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_one_path_in_the_shared_view_box() {
        let view_box = format!("0 0 {VIEW_BOX_SIZE} {VIEW_BOX_SIZE}");
        for (name, svg) in ICONS {
            assert_eq!(attribute(svg, "viewBox"), Some(view_box.as_str()), "{name}");
            assert_eq!(svg.matches("<path").count(), 1, "{name}");
            assert!(
                path(name).is_some_and(|data| data.starts_with('M')),
                "{name}"
            );
        }
    }

    #[test]
    fn an_unknown_icon_has_no_path() {
        assert_eq!(path("unknown"), None);
    }
}
