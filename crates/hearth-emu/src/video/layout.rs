//! Where the picture goes on the screen.

use std::fmt;
use std::str::FromStr;

/// A rectangle in surface pixels, from the top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn right(self) -> u32 {
        self.x + self.width
    }

    pub fn bottom(self) -> u32 {
        self.y + self.height
    }

    pub fn overlaps(self, other: Rect) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    /// The point (`x`, `y`) in parts of this rectangle: from 0 to 1 across its
    /// width and height, beyond outside of it.
    pub fn part(self, x: f64, y: f64) -> (f64, f64) {
        let part = |position: f64, start: u32, length: u32| {
            (position - f64::from(start)) / f64::from(length.max(1))
        };
        (part(x, self.x, self.width), part(y, self.y, self.height))
    }
}

/// `X,Y,WIDTHxHEIGHT`, as the game host takes it.
impl FromStr for Rect {
    type Err = String;

    fn from_str(argument: &str) -> Result<Rect, String> {
        let parse = || {
            let (x, rest) = argument.split_once(',')?;
            let (y, size) = rest.split_once(',')?;
            let (width, height) = size.split_once('x')?;
            // Sixteen bits: no sum of two overflows.
            let number = |text: &str| text.parse::<u16>().ok().map(u32::from);
            let rect = Rect {
                x: number(x)?,
                y: number(y)?,
                width: number(width)?,
                height: number(height)?,
            };
            (rect.width > 0 && rect.height > 0).then_some(rect)
        };
        parse().ok_or_else(|| "expected X,Y,WIDTHxHEIGHT".to_owned())
    }
}

impl fmt::Display for Rect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},{},{}x{}", self.x, self.y, self.width, self.height)
    }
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

/// The whole `width` x `height` screen: the picture stretched to it.
pub fn stretch(width: u32, height: u32) -> Rect {
    Rect {
        x: 0,
        y: 0,
        width,
        height,
    }
}

/// Where a picture of display aspect `aspect` goes on a `screen`, which it is stretched
/// to with `fill`.
pub fn picture(screen: (u32, u32), aspect: f32, fill: bool) -> Rect {
    if fill {
        stretch(screen.0, screen.1)
    } else {
        fit(screen.0, screen.1, aspect)
    }
}

/// The part of the picture, as a fraction of its width and height centred
/// on it, that covers a `screen` of another shape without distortion: the
/// picture scaled to cover the screen, cropped where it overflows.
pub fn cover(screen: (u32, u32), picture: Rect) -> (f32, f32) {
    if screen.0 == 0 || screen.1 == 0 || picture.width == 0 || picture.height == 0 {
        return (1.0, 1.0);
    }
    // Compared as products of integers, so that equal aspects crop nothing.
    let wide = u64::from(screen.0) * u64::from(picture.height);
    let tall = u64::from(screen.1) * u64::from(picture.width);
    if wide > tall {
        (1.0, (tall as f64 / wide as f64) as f32)
    } else {
        ((wide as f64 / tall as f64) as f32, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rectangle_is_read_as_it_is_written() {
        let rect = Rect {
            x: 40,
            y: 240,
            width: 320,
            height: 240,
        };
        assert_eq!("40,240,320x240".parse(), Ok(rect));
        assert_eq!(rect.to_string(), "40,240,320x240");
        for wrong in [
            "",
            "0,0",
            "0,0,1",
            "0,0,0x1",
            "-1,0,1x1",
            "0,0,1x1,",
            "0,0,65536x1",
        ] {
            assert!(wrong.parse::<Rect>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_point_is_told_in_parts_of_a_rectangle() {
        let rect = Rect {
            x: 100,
            y: 50,
            width: 200,
            height: 100,
        };
        assert_eq!(rect.part(100.0, 50.0), (0.0, 0.0));
        assert_eq!(rect.part(200.0, 125.0), (0.5, 0.75));
        assert_eq!(rect.part(0.0, 250.0), (-0.5, 2.0));
    }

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

    #[test]
    fn stretching_takes_the_whole_screen() {
        assert_eq!(
            stretch(1280, 800),
            Rect {
                x: 0,
                y: 0,
                width: 1280,
                height: 800
            }
        );
        assert_ne!(stretch(1280, 800), fit(1280, 800, 1.5));
    }

    #[test]
    fn a_wider_screen_crops_the_picture_vertically() {
        let (x, y) = cover((1280, 800), fit(1280, 800, 1.5));
        assert_eq!(x, 1.0);
        assert!((y - 0.9375).abs() < 1e-6, "{y}");
    }

    #[test]
    fn a_taller_screen_crops_the_picture_horizontally() {
        let (x, y) = cover((800, 1280), fit(800, 1280, 1.5));
        assert!((x - 0.625 / 1.5).abs() < 1e-3, "{x}");
        assert_eq!(y, 1.0);
    }

    #[test]
    fn a_picture_of_the_screen_shape_is_not_cropped() {
        assert_eq!(cover((1920, 1080), stretch(1920, 1080)), (1.0, 1.0));
        assert_eq!(cover((0, 0), stretch(0, 0)), (1.0, 1.0));
    }
}
