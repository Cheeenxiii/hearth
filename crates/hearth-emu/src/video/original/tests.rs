//! Each level and each screen drawn on a headless OpenGL ES context, and the
//! picture read back. The level 2 scenarios draw the level the GPU of the
//! headless compositor is fast enough for; these draw them all.

use std::ffi::c_void;
use std::rc::Rc;
use std::time::Duration;

use anyhow::Context as _;
use glow::HasContext as _;
use khronos_egl as egl;

use super::*;
use crate::video::rendering::{Handheld, Inputs, Kind, Lcd, Mask, Scanlines, State, Television};
use crate::video::screen::{Screen, Subpixel};

/// `EGL_PLATFORM_SURFACELESS_MESA`.
const PLATFORM_SURFACELESS: egl::Enum = 0x31DD;

/// The game's frame: 256x240, one line of it is 5 pixels of the picture.
const FRAME: (u32, u32) = (256, 240);
const PICTURE: (u32, u32) = (1280, 1200);
const LINE: u32 = 5;
/// The output's pixels from the picture's left edge to the screen's.
const ORIGIN_X: u32 = 7;

struct Headless {
    egl: egl::Instance<egl::Static>,
    display: egl::Display,
    context: egl::Context,
    surface: egl::Surface,
    gl: Rc<glow::Context>,
}

impl Headless {
    fn new() -> anyhow::Result<Headless> {
        let egl = egl::Instance::new(egl::Static);
        // SAFETY: the surfaceless platform takes no native display.
        let display = unsafe {
            egl.get_platform_display(
                PLATFORM_SURFACELESS,
                egl::DEFAULT_DISPLAY,
                &[egl::ATTRIB_NONE],
            )
        }?;
        egl.initialize(display)?;
        egl.bind_api(egl::OPENGL_ES_API)?;
        let config = egl
            .choose_first_config(
                display,
                &[
                    egl::SURFACE_TYPE,
                    egl::PBUFFER_BIT,
                    egl::RENDERABLE_TYPE,
                    egl::OPENGL_ES3_BIT,
                    egl::NONE,
                ],
            )?
            .context("no configuration renders OpenGL ES 3 off screen")?;
        let context = egl.create_context(
            display,
            config,
            None,
            &[egl::CONTEXT_MAJOR_VERSION, 3, egl::NONE],
        )?;
        let surface = egl.create_pbuffer_surface(
            display,
            config,
            &[egl::WIDTH, 1, egl::HEIGHT, 1, egl::NONE],
        )?;
        egl.make_current(display, Some(surface), Some(surface), Some(context))?;
        // SAFETY: the context is current on this thread for the life of the
        // value, and the loader returns its functions.
        let gl = Rc::new(unsafe {
            glow::Context::from_loader_function(|name| {
                egl.get_proc_address(name)
                    .map_or(std::ptr::null(), |f| f as *const c_void)
            })
        });
        Ok(Headless {
            egl,
            display,
            context,
            surface,
            gl,
        })
    }

    /// A frame in the core's `XRGB8888` format.
    fn frame(&self, pixel: impl Fn(u32, u32) -> [u8; 3]) -> anyhow::Result<Image> {
        self.frame_of(FRAME, pixel)
    }

    /// As [`Headless::frame`], in `size` pixels.
    fn frame_of(
        &self,
        size: (u32, u32),
        pixel: impl Fn(u32, u32) -> [u8; 3],
    ) -> anyhow::Result<Image> {
        let mut bytes = Vec::new();
        for y in 0..size.1 {
            for x in 0..size.0 {
                let [r, g, b] = pixel(x, y);
                bytes.extend([b, g, r, 0]);
            }
        }
        // SAFETY: the context is current and the objects are its own.
        unsafe {
            let texture = self.gl.create_texture().map_err(anyhow::Error::msg)?;
            self.gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            self.gl.tex_storage_2d(
                glow::TEXTURE_2D,
                1,
                glow::RGBA8,
                size.0 as i32,
                size.1 as i32,
            );
            self.gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                0,
                size.0 as i32,
                size.1 as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&bytes)),
            );
            for parameter in [glow::TEXTURE_MIN_FILTER, glow::TEXTURE_MAG_FILTER] {
                self.gl
                    .tex_parameter_i32(glow::TEXTURE_2D, parameter, glow::NEAREST as i32);
            }
            Ok(Image { texture, size })
        }
    }

    /// Draws `frame` with `chain` and reads the picture back, top row first.
    fn draw(
        &self,
        original: &mut Original,
        frame: Image,
        rendering: Rendering,
    ) -> anyhow::Result<Picture> {
        // SAFETY: the context is current and the objects are its own.
        unsafe {
            let vertex_array = self.gl.create_vertex_array().map_err(anyhow::Error::msg)?;
            self.gl.bind_vertex_array(Some(vertex_array));
            let placement = super::Picture {
                size: PICTURE,
                origin_x: ORIGIN_X,
            };
            let image = original.draw(frame, placement, rendering)?;
            let framebuffer = self.gl.create_framebuffer().map_err(anyhow::Error::msg)?;
            self.gl
                .bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            self.gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(image.texture),
                0,
            );
            let mut bytes = vec![0u8; (PICTURE.0 * PICTURE.1 * 4) as usize];
            self.gl.read_pixels(
                0,
                0,
                PICTURE.0 as i32,
                PICTURE.1 as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut bytes)),
            );
            Ok(Picture { bytes })
        }
    }
}

impl Drop for Headless {
    fn drop(&mut self) {
        let _ = self.egl.make_current(self.display, None, None, None);
        let _ = self.egl.destroy_surface(self.display, self.surface);
        let _ = self.egl.destroy_context(self.display, self.context);
        // The display is not terminated: EGL gives every test of the process
        // the same one and does not count its users, so the tests still
        // running would lose it.
    }
}

/// A picture read back: rows from the bottom, as the framebuffer has them.
struct Picture {
    bytes: Vec<u8>,
}

impl Picture {
    fn pixel(&self, x: u32, y: u32) -> [f32; 3] {
        let at = ((y * PICTURE.0 + x) * 4) as usize;
        [self.bytes[at], self.bytes[at + 1], self.bytes[at + 2]].map(f32::from)
    }

    /// The mean of a channel over the columns of one row.
    fn row(&self, y: u32, channel: usize, columns: std::ops::Range<u32>) -> f32 {
        let sum: f32 = columns.clone().map(|x| self.pixel(x, y)[channel]).sum();
        sum / columns.len() as f32
    }

    /// The channel along a row.
    fn along(&self, y: u32, channel: usize, columns: std::ops::Range<u32>) -> Vec<f32> {
        columns.map(|x| self.pixel(x, y)[channel]).collect()
    }
}

fn television(level: Level, mask: Mask, scanlines: Scanlines) -> Rendering {
    Rendering::Television(Television {
        level,
        mask,
        scanlines,
    })
}

fn original(headless: &Headless, level: Level) -> anyhow::Result<Original> {
    Original::television(&headless.gl, PixelFormat::Xrgb8888, 1.0 / 3.0, level)
}

/// The rows in the middle of the picture, where no edge reaches.
const MIDDLE: std::ops::Range<u32> = 400..800;
/// Columns whose width is a whole number of periods of every mask.
const COLUMNS: std::ops::Range<u32> = 300..900;

#[test]
fn every_level_draws_dark_scanlines_with_the_period_of_the_game_lines() -> anyhow::Result<()> {
    let headless = Headless::new()?;
    let frame = headless.frame(|_, _| [200, 200, 200])?;
    for level in Level::ALL {
        let mut chain = original(&headless, level)?;
        let picture = headless.draw(
            &mut chain,
            frame,
            television(level, Mask::None, Scanlines::Crisp),
        )?;
        let profile: Vec<f32> = MIDDLE.map(|y| picture.row(y, 1, COLUMNS)).collect();
        let (low, high) = profile
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), &v| (l.min(v), h.max(v)));
        assert!(high > 1.15 * low, "{level:?}: rows run {low} to {high}");
        let middle = (low + high) / 2.0;
        let starts: Vec<usize> = (1..profile.len())
            .filter(|&i| profile[i] < middle && profile[i - 1] >= middle)
            .collect();
        assert!(starts.len() > 20, "{level:?}: {} dark rows", starts.len());
        for pair in starts.windows(2) {
            assert_eq!(pair[1] - pair[0], LINE as usize, "{level:?}: {starts:?}");
        }
    }
    Ok(())
}

/// A picture with an edge in both directions.
fn quadrants(size: (u32, u32)) -> impl Fn(u32, u32) -> [u8; 3] {
    move |x, y| match (2 * x < size.0, 2 * y < size.1) {
        (true, true) => [200, 40, 40],
        (false, true) => [40, 200, 40],
        (true, false) => [40, 40, 200],
        (false, false) => [200, 200, 200],
    }
}

/// The two fields differ by 20 from their mean, which is what is drawn.
#[test]
fn an_interlaced_frame_is_drawn_with_the_scanlines_of_one_field() -> anyhow::Result<()> {
    let headless = Headless::new()?;
    let both = (FRAME.0, 2 * FRAME.1);
    let picture = quadrants(both);
    let field = |x, y: u32| {
        let color: [u8; 3] = picture(x, y);
        color.map(|c| if y.is_multiple_of(2) { c - 20 } else { c + 20 })
    };
    let (progressive, interlaced) = (
        headless.frame(quadrants(FRAME))?,
        headless.frame_of(both, field)?,
    );
    for level in Level::ALL {
        let mut chain = original(&headless, level)?;
        let look = television(level, Mask::Stripes(2), Scanlines::Crisp);
        let expected = headless.draw(&mut chain, progressive, look)?;
        let drawn = headless.draw(&mut chain, interlaced, look)?;
        assert!(drawn.bytes == expected.bytes, "{level:?}");
    }
    Ok(())
}

/// A game that changes the width of its picture keeps its chain, which must
/// then draw what one built for the new width does.
#[test]
fn a_television_follows_a_change_of_width() -> anyhow::Result<()> {
    let headless = Headless::new()?;
    let wide = (320, FRAME.1);
    let (before, after) = (
        headless.frame(quadrants(FRAME))?,
        headless.frame_of(wide, quadrants(wide))?,
    );
    for level in Level::ALL {
        let look = television(level, Mask::Stripes(2), Scanlines::Crisp);
        let mut kept = original(&headless, level)?;
        headless.draw(&mut kept, before, look)?;
        let drawn = headless.draw(&mut kept, after, look)?;
        let expected = headless.draw(&mut original(&headless, level)?, after, look)?;
        assert!(drawn.bytes == expected.bytes, "{level:?}");
    }
    Ok(())
}

#[test]
fn a_flat_colour_keeps_its_hue_and_its_brightness_through_composite_video() -> anyhow::Result<()> {
    let headless = Headless::new()?;
    for (colour, name) in [([255, 0, 0], "red"), ([255, 255, 255], "white")] {
        let frame = headless.frame(|_, _| colour)?;
        for level in Level::ALL {
            let mut chain = original(&headless, level)?;
            let picture = headless.draw(
                &mut chain,
                frame,
                television(level, Mask::None, Scanlines::Crisp),
            )?;
            // The brightest row of a scanline, as the beam draws it.
            let [r, g, b] = (400..405u32)
                .map(|y| [0, 1, 2].map(|channel| picture.row(y, channel, COLUMNS)))
                .fold([0.0f32; 3], |best, row| {
                    if row.iter().sum::<f32>() > best.iter().sum::<f32>() {
                        row
                    } else {
                        best
                    }
                });
            match name {
                "red" => assert!(r > 150.0 && g < 60.0 && b < 60.0, "{level:?}: {r} {g} {b}"),
                _ => assert!(
                    [r, g, b].iter().all(|&c| c > 190.0)
                        && r.max(g).max(b) - r.min(g).min(b) < 30.0,
                    "{level:?}: {r} {g} {b}"
                ),
            }
        }
    }
    Ok(())
}

/// The mean over the picture, mask and scanlines included, stays near the
/// game's colour, in encoded values out of 255. The tolerances are per level:
/// a few units above what the level measures, and below what a level that
/// washes colours out or darkens the picture does. White allows more than
/// the mid colours, which the mask hardly clips on: it cannot be brighter
/// than white between the stripes and the scanlines.
#[test]
fn every_level_keeps_the_mean_colour_of_the_game() -> anyhow::Result<()> {
    let headless = Headless::new()?;
    for level in Level::ALL {
        let (mid, white) = match level {
            Level::Reference => (12.0, 38.0),
            Level::Fast => (32.0, 48.0),
            Level::Lightest => (32.0, 76.0),
        };
        for (colour, tolerance) in [
            ([160, 80, 60], mid),
            ([60, 110, 170], mid),
            ([255, 255, 255], white),
        ] {
            let frame = headless.frame(|_, _| colour)?;
            let mut chain = original(&headless, level)?;
            let picture = headless.draw(
                &mut chain,
                frame,
                television(level, Mask::Stripes(2), Scanlines::Crisp),
            )?;
            let mean = [0, 1, 2].map(|channel| {
                let rows = MIDDLE.map(|y| picture.row(y, channel, COLUMNS));
                rows.sum::<f32>() / MIDDLE.len() as f32
            });
            assert!(
                mean.iter()
                    .zip(colour)
                    .all(|(&m, c)| (m - f32::from(c)).abs() <= tolerance),
                "{level:?}: {colour:?} is drawn as {mean:?}"
            );
        }
    }
    Ok(())
}

/// Whether `values` repeat with `period` and are not flat.
fn repeats_with(values: &[f32], period: usize) -> bool {
    let range = values.iter().cloned().fold(f32::MIN, f32::max)
        - values.iter().cloned().fold(f32::MAX, f32::min);
    range > 20.0
        && values
            .iter()
            .zip(&values[period..])
            .all(|(a, b)| (a - b).abs() < 0.1 * range)
}

#[test]
fn the_mask_follows_the_decision_and_aligns_to_the_screen() -> anyhow::Result<()> {
    let headless = Headless::new()?;
    let frame = headless.frame(|_, _| [255, 0, 0])?;
    for level in Level::ALL {
        let mut chain = original(&headless, level)?;
        // The row of a scanline's centre, where the beam is brightest.
        let mut along = |mask| -> anyhow::Result<Vec<f32>> {
            let picture =
                headless.draw(&mut chain, frame, television(level, mask, Scanlines::Crisp))?;
            let row = (400..405u32)
                .max_by(|&a, &b| {
                    picture
                        .row(a, 0, COLUMNS)
                        .total_cmp(&picture.row(b, 0, COLUMNS))
                })
                .context("no row")?;
            Ok(picture.along(row, 0, COLUMNS))
        };
        let flat = along(Mask::None)?;
        assert!(
            !repeats_with(&flat, 6),
            "{level:?}: a mask without one: {flat:?}"
        );

        let stripes = along(Mask::Stripes(2))?;
        assert!(
            repeats_with(&stripes, 6),
            "{level:?}: stripes of 2: {stripes:?}"
        );
        assert!(
            !repeats_with(&stripes, 3),
            "{level:?}: stripes of 2: {stripes:?}"
        );

        // Red is lit where the stripe of red is: every third pixel from the
        // screen's left edge, whatever the picture's.
        for (order, lit) in [(Subpixel::HorizontalRgb, 0), (Subpixel::HorizontalBgr, 2)] {
            let subpixels = along(Mask::Subpixels(order))?;
            assert!(repeats_with(&subpixels, 3), "{level:?}: {subpixels:?}");
            let brightest = (0..3)
                .max_by(|&a, &b| subpixels[a].total_cmp(&subpixels[b]))
                .context("no pixel")?;
            let screen_x = (COLUMNS.start + brightest as u32 + ORIGIN_X) % 3;
            assert_eq!(screen_x, lit, "{level:?}: {order:?}: {subpixels:?}");
        }
    }
    Ok(())
}

#[test]
fn soft_scanlines_are_less_deep_than_crisp_ones() -> anyhow::Result<()> {
    let headless = Headless::new()?;
    let frame = headless.frame(|_, _| [200, 200, 200])?;
    for level in Level::ALL {
        let mut chain = original(&headless, level)?;
        let mut depth = |scanlines| -> anyhow::Result<f32> {
            let picture =
                headless.draw(&mut chain, frame, television(level, Mask::None, scanlines))?;
            let profile: Vec<f32> = (400..405u32).map(|y| picture.row(y, 1, COLUMNS)).collect();
            let high = profile.iter().cloned().fold(f32::MIN, f32::max);
            let low = profile.iter().cloned().fold(f32::MAX, f32::min);
            Ok(low / high)
        };
        let (crisp, soft) = (depth(Scanlines::Crisp)?, depth(Scanlines::Soft)?);
        assert!(soft > crisp + 0.05, "{level:?}: crisp {crisp}, soft {soft}");
    }
    Ok(())
}

const HANDHELDS: [Handheld; 2] = [Handheld::GameBoyColor, Handheld::GameBoyAdvance];

fn lcd(headless: &Headless, handheld: Handheld) -> anyhow::Result<Original> {
    Original::lcd(&headless.gl, PixelFormat::Xrgb8888, handheld)
}

#[test]
fn an_lcd_draws_its_grid_at_the_period_of_the_game_pixels() -> anyhow::Result<()> {
    let headless = Headless::new()?;
    let frame = headless.frame(|_, _| [255, 0, 0])?;
    for handheld in HANDHELDS {
        let mut chain = lcd(&headless, handheld)?;
        // 256 game pixels over 1280: five output pixels each.
        let grid = headless.draw(&mut chain, frame, Rendering::Lcd(Lcd { grid: true }))?;
        let along = grid.along(600, 0, COLUMNS);
        assert!(repeats_with(&along, 5), "{handheld:?}: {along:?}");
        let plain = headless.draw(&mut chain, frame, Rendering::Lcd(Lcd { grid: false }))?;
        let along = plain.along(600, 0, COLUMNS);
        assert!(!repeats_with(&along, 5), "{handheld:?}: {along:?}");
    }
    Ok(())
}

/// Without its grid the screen of the Game Boy Color adds nothing to the
/// colours of the core, and its game pixels are solid.
#[test]
fn a_game_boy_color_pixel_without_grid_is_a_solid_block() -> anyhow::Result<()> {
    let headless = Headless::new()?;
    let checkers = |x: u32, y: u32| {
        if (x + y).is_multiple_of(2) {
            [200, 120, 40]
        } else {
            [40, 80, 200]
        }
    };
    let frame = headless.frame(checkers)?;
    let mut chain = lcd(&headless, Handheld::GameBoyColor)?;
    let picture = headless.draw(&mut chain, frame, Rendering::Lcd(Lcd { grid: false }))?;
    for (x, y) in [(100, 100), (101, 100), (101, 101)] {
        // The middle of the pixel; the first row read back is the frame's.
        let drawn = picture.pixel(x * LINE + 2, y * LINE + 2);
        let expected = checkers(x, y).map(f32::from);
        assert!(
            drawn
                .iter()
                .zip(expected)
                .all(|(d, e)| (d - e).abs() <= 2.0),
            "{x},{y}: {drawn:?} for {expected:?}"
        );
    }
    Ok(())
}

/// The red, green and blue subpixels are side by side, from left to right.
#[test]
fn a_game_boy_color_pixel_is_three_stripes() -> anyhow::Result<()> {
    let headless = Headless::new()?;
    let frame = headless.frame(|_, _| [255, 255, 255])?;
    let mut chain = lcd(&headless, Handheld::GameBoyColor)?;
    let picture = headless.draw(&mut chain, frame, Rendering::Lcd(Lcd { grid: true }))?;
    let darkest = |channel: usize| {
        (0..LINE).min_by(|&a, &b| {
            let at = |x| picture.pixel(COLUMNS.start + x, 602)[channel];
            at(a).total_cmp(&at(b))
        })
    };
    // A stripe is a third of a pixel after the one before, and so is its gap,
    // half a pixel from its middle.
    assert_eq!([0, 1, 2].map(darkest), [Some(3), Some(0), Some(1)]);
    Ok(())
}

/// At two and a half output pixels each, a seam between game pixels falls in
/// the middle of an output pixel, which mixes their light.
#[test]
fn game_boy_color_pixels_mix_their_light_at_a_seam() -> anyhow::Result<()> {
    const SIZE: (u32, u32) = (512, 480);
    const SEAM: u32 = 101;
    const AT_SEAM: u32 = SEAM * 5 / 2;
    let headless = Headless::new()?;
    let mut chain = lcd(&headless, Handheld::GameBoyColor)?;
    let look = Rendering::Lcd(Lcd { grid: false });

    let corner = headless.frame_of(SIZE, |x, y| [if x < SEAM && y < SEAM { 255 } else { 0 }; 3])?;
    let picture = headless.draw(&mut chain, corner, look)?;
    let inside = 100;
    for (x, y, light) in [
        (inside, inside, 1.0),
        (AT_SEAM, inside, 0.5),
        (inside, AT_SEAM, 0.5),
        (AT_SEAM, AT_SEAM, 0.25f32),
    ] {
        let (drawn, expected) = (picture.pixel(x, y)[1], 255.0 * light.sqrt());
        assert!(
            (drawn - expected).abs() <= 2.0,
            "{x},{y}: {drawn} for {expected}"
        );
    }

    let mut chain = lcd(&headless, Handheld::GameBoyColor)?;
    let white = headless.frame_of(SIZE, |_, _| [255; 3])?;
    let picture = headless.draw(&mut chain, white, look)?;
    for (x, y) in [
        (0, 0),
        (PICTURE.0 - 1, 0),
        (0, PICTURE.1 - 1),
        (PICTURE.0 - 1, PICTURE.1 - 1),
    ] {
        assert_eq!(picture.pixel(x, y), [255.0; 3], "the corner {x},{y}");
    }
    Ok(())
}

/// The lower left corner of a subpixel is dark: a transistor covers it.
#[test]
fn a_game_boy_color_subpixel_has_a_notch() -> anyhow::Result<()> {
    let headless = Headless::new()?;
    let frame = headless.frame(|_, _| [255, 255, 255])?;
    let mut chain = lcd(&headless, Handheld::GameBoyColor)?;
    let picture = headless.draw(&mut chain, frame, Rendering::Lcd(Lcd { grid: true }))?;
    // Green is in the middle of the game pixel, the first and last rows of
    // which it covers alike but for the notch.
    let green = |x, y| picture.pixel(COLUMNS.start + x, 600 + y)[1];
    let (left, right) = (1, 3);
    assert!(green(left, LINE - 1) < 0.8 * green(left, 0));
    assert_eq!(green(right, LINE - 1), green(right, 0));
    Ok(())
}

/// An LCD whose frame turned from white to black, and the brightness of a row
/// of its picture.
struct Response<'a> {
    headless: &'a Headless,
    chain: Original,
    frame: Image,
    /// The brightness of the white frame.
    settled: f32,
}

impl Response<'_> {
    fn from_white_to_black(
        headless: &Headless,
        handheld: Handheld,
    ) -> anyhow::Result<Response<'_>> {
        let white = headless.frame(|_, _| [255, 255, 255])?;
        let mut response = Response {
            headless,
            chain: lcd(headless, handheld)?,
            frame: white,
            settled: 0.0,
        };
        response.settled = response.draw()?;
        response.frame = headless.frame(|_, _| [0, 0, 0])?;
        Ok(response)
    }

    fn draw(&mut self) -> anyhow::Result<f32> {
        let rendering = Rendering::Lcd(Lcd { grid: false });
        let picture = self.headless.draw(&mut self.chain, self.frame, rendering)?;
        Ok(picture.row(600, 1, COLUMNS))
    }

    fn draw_after_a_frame(&mut self) -> anyhow::Result<f32> {
        self.chain.frame_passed();
        self.draw()
    }
}

#[test]
fn lcd_pixels_take_a_few_frames_to_change() -> anyhow::Result<()> {
    let headless = Headless::new()?;
    for handheld in HANDHELDS {
        let mut response = Response::from_white_to_black(&headless, handheld)?;
        let settled = response.settled;
        let mut after = Vec::new();
        for _ in 0..5 {
            after.push(response.draw_after_a_frame()?);
        }
        assert!(
            after[0] > 0.2 * settled && after[0] < 0.8 * settled,
            "{handheld:?}: {after:?}"
        );
        assert!(
            after.windows(2).all(|w| w[1] <= w[0]),
            "{handheld:?}: {after:?}"
        );
        assert!(after[4] < 0.02 * settled, "{handheld:?}: {after:?}");
    }
    Ok(())
}

#[test]
fn lcd_pixels_do_not_move_when_a_frame_is_presented_again() -> anyhow::Result<()> {
    let headless = Headless::new()?;
    let mut response = Response::from_white_to_black(&headless, Handheld::GameBoyAdvance)?;
    let once = response.draw_after_a_frame()?;
    assert!(once > 0.2 * response.settled, "{once}");
    for _ in 0..4 {
        assert_eq!(response.draw()?, once);
    }
    Ok(())
}

#[test]
fn lcd_pixels_settle_on_the_frame_a_game_is_paused_on() -> anyhow::Result<()> {
    let headless = Headless::new()?;
    let mut response = Response::from_white_to_black(&headless, Handheld::GameBoyAdvance)?;
    response.draw_after_a_frame()?;
    response.chain.frame_stays();
    let paused = response.draw()?;
    assert!(paused < 0.02 * response.settled, "{paused}");
    Ok(())
}

fn settle_with(headless: &Headless, kind: Kind) -> anyhow::Result<Settled> {
    let frame = headless.frame(|_, _| [255, 0, 0])?;
    let inputs = Inputs::new(Some(kind), FRAME, PICTURE, Screen::UNKNOWN);
    let probe = Probe {
        frame,
        picture: super::Picture {
            size: PICTURE,
            origin_x: ORIGIN_X,
        },
        inputs: &inputs,
        frame_period: Duration::from_micros(16_667),
        cache: &Cache::default(),
    };
    // SAFETY: the context is current and the objects are its own.
    unsafe {
        let vertex_array = headless
            .gl
            .create_vertex_array()
            .map_err(anyhow::Error::msg)?;
        headless.gl.bind_vertex_array(Some(vertex_array));
    }
    Ok(settle(&headless.gl, PixelFormat::Xrgb8888, kind, &probe))
}

#[test]
fn a_television_settles_at_a_level_and_an_lcd_without_one() -> anyhow::Result<()> {
    let headless = Headless::new()?;
    let television = settle_with(
        &headless,
        Kind::Television {
            phase_per_scanline: 0.0,
        },
    )?;
    assert!(
        matches!(television.state(), State::Television(_)),
        "{:?}",
        television.state()
    );
    for handheld in HANDHELDS {
        let lcd = settle_with(&headless, Kind::HandheldLcd(handheld))?;
        assert_eq!(lcd.state(), State::Lcd);
    }
    Ok(())
}
