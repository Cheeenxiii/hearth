//! Where the picture goes on the screen.

/// A rectangle in surface pixels, from the top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// The largest rectangle of display aspect `aspect` centred on a
/// `width` x `height` screen.
pub fn fit(width: u32, height: u32, aspect: f32) -> Rect {
    if width == 0 || height == 0 || !aspect.is_finite() || aspect <= 0.0 {
        return Rect {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        };
    }
    let aspect = f64::from(aspect);
    let (w, h) = (f64::from(width), f64::from(height));
    let (fit_w, fit_h) = if w / h > aspect {
        (h * aspect, h)
    } else {
        (w, w / aspect)
    };
    // Both are within the screen, so the conversions cannot overflow.
    let fit_w = (fit_w.round() as u32).min(width);
    let fit_h = (fit_h.round() as u32).min(height);
    Rect {
        x: (width - fit_w) / 2,
        y: (height - fit_h) / 2,
        width: fit_w,
        height: fit_h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_boy_advance_fills_a_steam_deck_panel_height() {
        assert_eq!(
            fit(1280, 800, 1.5),
            Rect {
                x: 40,
                y: 0,
                width: 1200,
                height: 800
            }
        );
    }

    #[test]
    fn a_wide_picture_on_a_tall_screen_is_letterboxed() {
        assert_eq!(
            fit(800, 1280, 1.5),
            Rect {
                x: 0,
                y: 373,
                width: 800,
                height: 533
            }
        );
    }

    #[test]
    fn a_matching_aspect_fills_the_screen() {
        assert_eq!(
            fit(1920, 1080, 16.0 / 9.0),
            Rect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080
            }
        );
    }

    #[test]
    fn degenerate_inputs_give_an_empty_picture() {
        assert_eq!(fit(0, 800, 1.5).width, 0);
        assert_eq!(fit(1280, 800, 0.0).width, 0);
        assert_eq!(fit(1280, 800, f32::NAN).width, 0);
    }
}
