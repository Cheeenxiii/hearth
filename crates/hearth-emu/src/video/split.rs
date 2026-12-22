//! The screens of a console, in the one picture its core draws.

use anyhow::ensure;

use super::layout::Rect;
use crate::libretro::Geometry;

/// The screens a console with two of them has.
pub const SCREENS: usize = 2;
/// The one of them that is a touch screen.
pub const TOUCH_SCREEN: usize = 1;

/// Where each screen is in the core's picture, in the console's own pixels.
/// A core that draws more pixels than the console had draws a whole number of
/// them for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Split {
    screens: [Rect; SCREENS],
    /// The picture that the screens span.
    size: (u32, u32),
}

impl Split {
    /// The screens given on the command line, screen 0 first; none is the
    /// whole picture on one screen.
    pub fn new(screens: &[Rect]) -> anyhow::Result<Option<Split>> {
        if screens.is_empty() {
            return Ok(None);
        }
        let screens: [Rect; SCREENS] = screens.try_into().map_err(|_| {
            anyhow::anyhow!("a console has one screen or two, not {}", screens.len())
        })?;
        let [first, second] = screens;
        ensure!(
            !first.overlaps(second),
            "the screens {first} and {second} overlap"
        );
        let size = (
            first.right().max(second.right()),
            first.bottom().max(second.bottom()),
        );
        Ok(Some(Split { screens, size }))
    }

    /// The part of a picture of `size` pixels that each screen shows.
    pub fn regions(&self, size: (u32, u32)) -> anyhow::Result<[Rect; SCREENS]> {
        let scale = size.0 / self.size.0;
        ensure!(
            scale > 0 && (self.size.0 * scale, self.size.1 * scale) == size,
            "the core drew {}x{} pixels, not a multiple of the {}x{} its screens span",
            size.0,
            size.1,
            self.size.0,
            self.size.1
        );
        Ok(self.screens.map(|screen| Rect {
            x: screen.x * scale,
            y: screen.y * scale,
            width: screen.width * scale,
            height: screen.height * scale,
        }))
    }

    /// The picture of one screen. The pixels of these consoles are square.
    pub fn geometry(&self, screen: usize) -> Geometry {
        let Rect { width, height, .. } = self.screens[screen];
        Geometry {
            width,
            height,
            max_width: width,
            max_height: height,
            aspect: width as f32 / height as f32,
        }
    }

    /// The picture of the touch screen.
    pub fn touch_screen(&self) -> Geometry {
        self.geometry(TOUCH_SCREEN)
    }

    /// The point `at` of the touch screen, from 0 to 1 across it, as a libretro
    /// pointer over the whole picture: -0x7fff to 0x7fff from edge to edge. It
    /// is the centre of the console's pixel there, so that no rounding of the
    /// core moves it to another pixel or another screen.
    pub fn pointer(&self, at: (f64, f64)) -> (i16, i16) {
        let Rect {
            x,
            y,
            width,
            height,
        } = self.screens[TOUCH_SCREEN];
        let axis = |start: u32, length: u32, at: f64, whole: u32| {
            let pixel = (at * f64::from(length)).floor();
            let pixel = pixel.clamp(0.0, f64::from(length - 1));
            let position = (f64::from(start) + pixel + 0.5) / f64::from(whole);
            // From -0x7fff to 0x7fff, since the position is from 0 to 1.
            (position * f64::from(0xfffe) - f64::from(0x7fff)).round() as i16
        };
        (
            axis(x, width, at.0, self.size.0),
            axis(y, height, at.1, self.size.1),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(screens: &[&str]) -> anyhow::Result<Option<Split>> {
        let screens: Result<Vec<Rect>, String> = screens.iter().map(|s| s.parse()).collect();
        Split::new(&screens.map_err(anyhow::Error::msg)?)
    }

    fn two_screens(screens: [&str; 2]) -> anyhow::Result<Split> {
        split(&screens)?.ok_or_else(|| anyhow::anyhow!("one screen"))
    }

    /// The pixel a core finds for a pointer, on an axis of `length` pixels.
    fn pixel(pointer: i16, length: i32) -> i32 {
        (i32::from(pointer) + 0x7fff) * length / 0xfffe
    }

    #[test]
    fn a_console_has_one_screen_or_two() -> anyhow::Result<()> {
        assert_eq!(split(&[])?, None);
        assert!(split(&["0,0,256x192"]).is_err());
        assert!(split(&["0,0,8x8", "0,8,8x8", "0,16,8x8"]).is_err());
        assert!(split(&["0,0,256x192", "0,191,256x192"]).is_err());
        Ok(())
    }

    #[test]
    fn each_screen_is_a_part_of_the_picture_at_any_whole_scale() -> anyhow::Result<()> {
        let split = two_screens(["0,0,400x240", "40,240,320x240"])?;
        let rect = |x, y, width, height| Rect {
            x,
            y,
            width,
            height,
        };
        assert_eq!(
            split.regions((400, 480))?,
            [rect(0, 0, 400, 240), rect(40, 240, 320, 240)]
        );
        assert_eq!(
            split.regions((1200, 1440))?,
            [rect(0, 0, 1200, 720), rect(120, 720, 960, 720)]
        );
        for wrong in [(400, 240), (800, 480), (600, 720), (0, 0), (399, 480)] {
            assert!(split.regions(wrong).is_err(), "{wrong:?}");
        }
        Ok(())
    }

    #[test]
    fn a_pointer_is_on_the_pixel_touched_and_never_on_the_other_screen() -> anyhow::Result<()> {
        let split = two_screens(["0,0,256x192", "0,192,256x192"])?;
        for (at, expected) in [
            ((0.0, 0.0), (0, 192)),
            ((1.0, 1.0), (255, 383)),
            ((-3.0, -3.0), (0, 192)),
            ((0.5, 0.5), (128, 288)),
        ] {
            let (x, y) = split.pointer(at);
            assert_eq!((pixel(x, 256), pixel(y, 384)), expected, "{at:?}");
        }
        for row in 0..192 {
            let (_, y) = split.pointer((0.0, (f64::from(row) + 0.25) / 192.0));
            assert_eq!(pixel(y, 384), 192 + row);
        }
        Ok(())
    }

    #[test]
    fn a_screen_that_is_narrower_than_the_picture_keeps_its_margin() -> anyhow::Result<()> {
        let split = two_screens(["0,0,400x240", "40,240,320x240"])?;
        for column in 0..320 {
            let (x, _) = split.pointer(((f64::from(column) + 0.5) / 320.0, 0.0));
            assert_eq!(pixel(x, 400), 40 + column);
        }
        Ok(())
    }
}
