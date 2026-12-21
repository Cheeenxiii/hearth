//! The vendored Material Symbols, as the path data the view fills.
//!
//! Each icon is one SVG path in a 960-unit view box whose top is at -960
//! (`assets/material-symbols/`). The files are embedded at build time; the
//! view draws the path itself, in the colour of the text beside it, so no
//! image is decoded and tinted.

/// Material Symbols names and their files.
const ICONS: [(&str, &str); 7] = [
    (
        "close",
        include_str!("../assets/material-symbols/close.svg"),
    ),
    (
        "grid_view",
        include_str!("../assets/material-symbols/grid_view.svg"),
    ),
    ("home", include_str!("../assets/material-symbols/home.svg")),
    (
        "play_arrow",
        include_str!("../assets/material-symbols/play_arrow.svg"),
    ),
    (
        "progress_activity",
        include_str!("../assets/material-symbols/progress_activity.svg"),
    ),
    (
        "sports_esports",
        include_str!("../assets/material-symbols/sports_esports.svg"),
    ),
    (
        "warning",
        include_str!("../assets/material-symbols/warning.svg"),
    ),
];

/// The view box of every icon: x, y, width, height.
pub const VIEW_BOX: [i32; 4] = [0, -960, 960, 960];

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
        let view_box = VIEW_BOX.map(|value| value.to_string()).join(" ");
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
        assert_eq!(path("usb"), None);
    }
}
