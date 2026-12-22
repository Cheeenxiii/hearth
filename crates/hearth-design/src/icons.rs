//! The vendored Phosphor icons, as the path data the view fills.
//!
//! Each icon is one SVG path in a 256-unit view box (`assets/phosphor/`). The
//! files are embedded at build time; the view draws the path itself, in the
//! colour of the text beside it, so no image is decoded and tinted.

/// Phosphor names and their files, in the style that
/// `docs/design/design-system.md` gives each: fill, or bold for a glyph that
/// is only lines.
const ICONS: [(&str, &str); 26] = [
    (
        "arrow-clockwise",
        include_str!("../assets/phosphor/arrow-clockwise-bold.svg"),
    ),
    (
        "caret-left",
        include_str!("../assets/phosphor/caret-left-bold.svg"),
    ),
    (
        "caret-right",
        include_str!("../assets/phosphor/caret-right-bold.svg"),
    ),
    ("check", include_str!("../assets/phosphor/check-bold.svg")),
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
    (
        "download-simple",
        include_str!("../assets/phosphor/download-simple-bold.svg"),
    ),
    (
        "game-controller",
        include_str!("../assets/phosphor/game-controller-fill.svg"),
    ),
    (
        "gear-six",
        include_str!("../assets/phosphor/gear-six-fill.svg"),
    ),
    ("house", include_str!("../assets/phosphor/house-fill.svg")),
    (
        "monitor",
        include_str!("../assets/phosphor/monitor-fill.svg"),
    ),
    ("moon", include_str!("../assets/phosphor/moon-fill.svg")),
    (
        "pencil-simple",
        include_str!("../assets/phosphor/pencil-simple-fill.svg"),
    ),
    ("play", include_str!("../assets/phosphor/play-fill.svg")),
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
    ("user", include_str!("../assets/phosphor/user-fill.svg")),
    (
        "warning",
        include_str!("../assets/phosphor/warning-fill.svg"),
    ),
    (
        "warning-circle",
        include_str!("../assets/phosphor/warning-circle-fill.svg"),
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

/// The value of the first attribute called `name` in an SVG document.
fn attribute<'a>(svg: &'a str, name: &str) -> Option<&'a str> {
    let marker = format!(" {name}=\"");
    let start = svg.find(&marker)? + marker.len();
    let end = start + svg[start..].find('"')?;
    Some(&svg[start..end])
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
