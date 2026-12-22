//! The vendored button glyphs of Kenney Input Prompts, as the path data the
//! view fills.
//!
//! Each glyph is one SVG path in a 64-unit square
//! (`assets/kenney-input-prompts/`), drawn within a margin of 8 units that
//! the view leaves out, so that a glyph is as large as the size it is given.

use crate::svg::attribute;

/// The glyphs under their names in Kenney Input Prompts.
const GLYPHS: [(&str, &str); 22] = [
    (
        "playstation5_button_options",
        include_str!("../assets/kenney-input-prompts/playstation5_button_options.svg"),
    ),
    (
        "playstation_button_circle",
        include_str!("../assets/kenney-input-prompts/playstation_button_circle.svg"),
    ),
    (
        "playstation_button_cross",
        include_str!("../assets/kenney-input-prompts/playstation_button_cross.svg"),
    ),
    (
        "playstation_button_triangle",
        include_str!("../assets/kenney-input-prompts/playstation_button_triangle.svg"),
    ),
    (
        "playstation_trigger_l1_alternative",
        include_str!("../assets/kenney-input-prompts/playstation_trigger_l1_alternative.svg"),
    ),
    (
        "playstation_trigger_r1_alternative",
        include_str!("../assets/kenney-input-prompts/playstation_trigger_r1_alternative.svg"),
    ),
    (
        "steamdeck_button_l1",
        include_str!("../assets/kenney-input-prompts/steamdeck_button_l1.svg"),
    ),
    (
        "steamdeck_button_r1",
        include_str!("../assets/kenney-input-prompts/steamdeck_button_r1.svg"),
    ),
    (
        "switch_button_l",
        include_str!("../assets/kenney-input-prompts/switch_button_l.svg"),
    ),
    (
        "switch_button_plus",
        include_str!("../assets/kenney-input-prompts/switch_button_plus.svg"),
    ),
    (
        "switch_button_r",
        include_str!("../assets/kenney-input-prompts/switch_button_r.svg"),
    ),
    (
        "switch_buttons_down_outline",
        include_str!("../assets/kenney-input-prompts/switch_buttons_down_outline.svg"),
    ),
    (
        "switch_buttons_right_outline",
        include_str!("../assets/kenney-input-prompts/switch_buttons_right_outline.svg"),
    ),
    (
        "switch_buttons_up_outline",
        include_str!("../assets/kenney-input-prompts/switch_buttons_up_outline.svg"),
    ),
    (
        "xbox_button_a",
        include_str!("../assets/kenney-input-prompts/xbox_button_a.svg"),
    ),
    (
        "xbox_button_b",
        include_str!("../assets/kenney-input-prompts/xbox_button_b.svg"),
    ),
    (
        "xbox_button_menu",
        include_str!("../assets/kenney-input-prompts/xbox_button_menu.svg"),
    ),
    (
        "xbox_button_x",
        include_str!("../assets/kenney-input-prompts/xbox_button_x.svg"),
    ),
    (
        "xbox_button_y",
        include_str!("../assets/kenney-input-prompts/xbox_button_y.svg"),
    ),
    (
        "xbox_dpad_horizontal_outline",
        include_str!("../assets/kenney-input-prompts/xbox_dpad_horizontal_outline.svg"),
    ),
    (
        "xbox_lb",
        include_str!("../assets/kenney-input-prompts/xbox_lb.svg"),
    ),
    (
        "xbox_rb",
        include_str!("../assets/kenney-input-prompts/xbox_rb.svg"),
    ),
];

/// The margin around every glyph's drawing in its file.
pub const MARGIN: i32 = 8;
/// The side of the square every glyph's drawing fills at least in height or
/// in width, but for a unit or two, inside the margin.
pub const DRAWING_SIZE: i32 = 48;

/// The SVG path data of the glyph called `name`.
pub fn path(name: &str) -> Option<&'static str> {
    let (_, svg) = GLYPHS.iter().find(|(glyph, _)| *glyph == name)?;
    attribute(svg, "d")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_glyph_is_one_path_that_fills_the_drawing_square() {
        let side = (2 * MARGIN + DRAWING_SIZE).to_string();
        for (name, svg) in GLYPHS {
            assert_eq!(attribute(svg, "width"), Some(side.as_str()), "{name}");
            assert_eq!(attribute(svg, "height"), Some(side.as_str()), "{name}");
            assert_eq!(svg.matches("<path").count(), 1, "{name}");
            // Absolute moves, lines and curves only: every number is a
            // coordinate.
            let data = path(name).unwrap_or_default();
            let coordinates: Vec<f32> = data
                .split(['M', 'L', 'Q', ' '])
                .filter(|number| !number.is_empty())
                .map(|number| number.parse().unwrap_or(f32::NAN))
                .collect();
            let first = MARGIN as f32;
            let last = (MARGIN + DRAWING_SIZE) as f32;
            // The control point of a curve may lie outside what it draws.
            assert!(
                coordinates
                    .iter()
                    .all(|c| (first - 1.0..=last + 1.0).contains(c)),
                "{name}"
            );
            assert!(coordinates.iter().any(|&c| c <= first + 2.0), "{name}");
            assert!(coordinates.iter().any(|&c| c >= last - 2.0), "{name}");
        }
    }

    #[test]
    fn an_unknown_glyph_has_no_path() {
        assert_eq!(path("unknown"), None);
    }
}
