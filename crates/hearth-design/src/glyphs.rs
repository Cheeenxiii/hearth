//! The vendored button glyphs of Kenney Input Prompts, as the path data the
//! view fills.
//!
//! Each glyph is one SVG path in a 64-unit square
//! (`assets/kenney-input-prompts/`), drawn within a margin of 8 units that
//! the view leaves out, so that a round button is as large as the size it is
//! given, and a trigger or a menu button a little smaller.

use crate::svg::attribute;

/// The glyphs under their names in Kenney Input Prompts.
const GLYPHS: [(&str, &str); 43] = [
    (
        "playstation5_button_create",
        include_str!("../assets/kenney-input-prompts/playstation5_button_create.svg"),
    ),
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
        "playstation_button_l3",
        include_str!("../assets/kenney-input-prompts/playstation_button_l3.svg"),
    ),
    (
        "playstation_button_r3",
        include_str!("../assets/kenney-input-prompts/playstation_button_r3.svg"),
    ),
    (
        "playstation_button_square",
        include_str!("../assets/kenney-input-prompts/playstation_button_square.svg"),
    ),
    (
        "playstation_button_triangle",
        include_str!("../assets/kenney-input-prompts/playstation_button_triangle.svg"),
    ),
    (
        "playstation_trigger_l1",
        include_str!("../assets/kenney-input-prompts/playstation_trigger_l1.svg"),
    ),
    (
        "playstation_trigger_l2",
        include_str!("../assets/kenney-input-prompts/playstation_trigger_l2.svg"),
    ),
    (
        "playstation_trigger_r1",
        include_str!("../assets/kenney-input-prompts/playstation_trigger_r1.svg"),
    ),
    (
        "playstation_trigger_r2",
        include_str!("../assets/kenney-input-prompts/playstation_trigger_r2.svg"),
    ),
    (
        "switch_button_home",
        include_str!("../assets/kenney-input-prompts/switch_button_home.svg"),
    ),
    (
        "switch_button_l",
        include_str!("../assets/kenney-input-prompts/switch_button_l.svg"),
    ),
    (
        "switch_button_minus",
        include_str!("../assets/kenney-input-prompts/switch_button_minus.svg"),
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
        "switch_button_zl",
        include_str!("../assets/kenney-input-prompts/switch_button_zl.svg"),
    ),
    (
        "switch_button_zr",
        include_str!("../assets/kenney-input-prompts/switch_button_zr.svg"),
    ),
    (
        "switch_buttons_down_outline",
        include_str!("../assets/kenney-input-prompts/switch_buttons_down_outline.svg"),
    ),
    (
        "switch_buttons_left_outline",
        include_str!("../assets/kenney-input-prompts/switch_buttons_left_outline.svg"),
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
        "xbox_button_view",
        include_str!("../assets/kenney-input-prompts/xbox_button_view.svg"),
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
        "xbox_dpad",
        include_str!("../assets/kenney-input-prompts/xbox_dpad.svg"),
    ),
    (
        "xbox_dpad_down_outline",
        include_str!("../assets/kenney-input-prompts/xbox_dpad_down_outline.svg"),
    ),
    (
        "xbox_dpad_horizontal_outline",
        include_str!("../assets/kenney-input-prompts/xbox_dpad_horizontal_outline.svg"),
    ),
    (
        "xbox_dpad_left_outline",
        include_str!("../assets/kenney-input-prompts/xbox_dpad_left_outline.svg"),
    ),
    (
        "xbox_dpad_right_outline",
        include_str!("../assets/kenney-input-prompts/xbox_dpad_right_outline.svg"),
    ),
    (
        "xbox_dpad_up_outline",
        include_str!("../assets/kenney-input-prompts/xbox_dpad_up_outline.svg"),
    ),
    (
        "xbox_dpad_vertical_outline",
        include_str!("../assets/kenney-input-prompts/xbox_dpad_vertical_outline.svg"),
    ),
    (
        "xbox_guide",
        include_str!("../assets/kenney-input-prompts/xbox_guide.svg"),
    ),
    (
        "xbox_lb",
        include_str!("../assets/kenney-input-prompts/xbox_lb.svg"),
    ),
    (
        "xbox_ls",
        include_str!("../assets/kenney-input-prompts/xbox_ls.svg"),
    ),
    (
        "xbox_lt",
        include_str!("../assets/kenney-input-prompts/xbox_lt.svg"),
    ),
    (
        "xbox_rb",
        include_str!("../assets/kenney-input-prompts/xbox_rb.svg"),
    ),
    (
        "xbox_rs",
        include_str!("../assets/kenney-input-prompts/xbox_rs.svg"),
    ),
    (
        "xbox_rt",
        include_str!("../assets/kenney-input-prompts/xbox_rt.svg"),
    ),
];

/// The margin around every glyph's drawing in its file.
pub const MARGIN: i32 = 8;
/// The side of the square that holds every glyph's drawing, inside the margin.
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
    fn every_glyph_is_one_path_in_the_drawing_square() {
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
            // Some strokes end a little past the margin.
            let square = MARGIN as f32 - 1.0..=(MARGIN + DRAWING_SIZE) as f32 + 1.0;
            assert!(coordinates.iter().all(|c| square.contains(c)), "{name}");
            let least = coordinates.iter().copied().fold(f32::MAX, f32::min);
            let most = coordinates.iter().copied().fold(f32::MIN, f32::max);
            assert!(most - least >= 40.0, "{name} is small");
        }
    }

    #[test]
    fn an_unknown_glyph_has_no_path() {
        assert_eq!(path("unknown"), None);
    }
}
