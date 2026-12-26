use std::ffi::c_void;
use std::fs::File;
use std::io::Write as _;
use std::os::fd::AsFd as _;

use anyhow::{Context as _, Result};
use glow::HasContext as _;
use hearth_decoder::{GpuLayer, GpuPlane, MemoryPlane};
use khronos_egl as egl;

use super::{GR88, LINEAR, Painter, R8, Shown, fit, plane_size};

/// `EGL_PLATFORM_SURFACELESS_MESA`.
const PLATFORM_SURFACELESS: egl::Enum = 0x31DD;

/// A colour as Y, U and V, and as the red, green and blue that it is on a screen.
type Colour = ([u8; 3], [u8; 3]);

const RED: Colour = ([83, 106, 192], [0xc0, 0x30, 0x20]);
const WHITE: Colour = ([235, 128, 128], [255, 255, 255]);
const BLACK: Colour = ([16, 128, 128], [0, 0, 0]);
const BLUE: Colour = ([32, 240, 118], [0, 0, 255]);
/// From left to right, then down.
const QUARTERS: [Colour; 4] = [RED, WHITE, BLACK, BLUE];

/// A painter with a context and a window of its own.
struct Window {
    painter: Option<Painter>,
    size: (u32, u32),
    egl: egl::Instance<egl::Static>,
    display: egl::Display,
    context: egl::Context,
    surface: egl::Surface,
}

impl Window {
    fn new(size: (u32, u32)) -> Result<Self> {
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
        let attributes = [
            egl::SURFACE_TYPE,
            egl::PBUFFER_BIT,
            egl::RENDERABLE_TYPE,
            egl::OPENGL_ES3_BIT,
            egl::RED_SIZE,
            8,
            egl::NONE,
        ];
        let config = egl
            .choose_first_config(display, &attributes)?
            .context("no configuration")?;
        let context = egl.create_context(
            display,
            config,
            None,
            &[egl::CONTEXT_MAJOR_VERSION, 3, egl::NONE],
        )?;
        let surface = egl.create_pbuffer_surface(
            display,
            config,
            &[
                egl::WIDTH,
                size.0.try_into()?,
                egl::HEIGHT,
                size.1.try_into()?,
                egl::NONE,
            ],
        )?;
        egl.make_current(display, Some(surface), Some(surface), Some(context))?;
        // SAFETY: the context is current on this thread until the window is dropped, after the
        // painter.
        let painter = unsafe {
            let gl = glow::Context::from_loader_function(|name| {
                egl.get_proc_address(name)
                    .map_or(std::ptr::null(), |function| function as *const c_void)
            });
            Painter::new(gl, display)?
        };
        Ok(Self {
            painter: Some(painter),
            size,
            egl,
            display,
            context,
            surface,
        })
    }

    fn painter(&mut self) -> Result<&mut Painter> {
        self.painter.as_mut().context("dropped")
    }

    /// Takes a picture of four quarters from memory.
    fn show(&mut self, size: (u32, u32), quarters: [Colour; 4]) -> Result<()> {
        // What is past the end of a line is never drawn.
        const REST: usize = 5;
        let planes = [0, 1, 2].map(|plane| {
            let (width, _) = plane_size(size, plane);
            let mut samples = samples(size, quarters, plane, REST);
            samples.truncate(samples.len() - REST);
            (samples, width as usize + REST)
        });
        let planes = planes.each_ref().map(|(samples, pitch)| MemoryPlane {
            samples,
            pitch: *pitch,
        });
        self.painter()?.show_memory(size, &planes)
    }

    /// Draws, and gives the pixels from the top.
    fn draw(&mut self) -> Result<Vec<Vec<[u8; 4]>>> {
        let (width, height) = self.size;
        let mut bytes = vec![0; width as usize * height as usize * 4];
        let painter = self.painter()?;
        painter.draw((width, height))?;
        // SAFETY: the context is current, and the bytes are as many as are written.
        unsafe {
            painter.gl.read_pixels(
                0,
                0,
                width.try_into()?,
                height.try_into()?,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut bytes)),
            );
        }
        let pixels: Vec<[u8; 4]> = bytes
            .chunks_exact(4)
            .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]])
            .collect();
        let lines = pixels.chunks(width as usize).rev();
        Ok(lines.map(<[_]>::to_vec).collect())
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.painter = None;
        // The display is not terminated: every test of the process has the same one.
        let _ = self.egl.make_current(self.display, None, None, None);
        let _ = self.egl.destroy_surface(self.display, self.surface);
        let _ = self.egl.destroy_context(self.display, self.context);
    }
}

/// The samples of a plane of a picture of four quarters, with `rest` more after each line.
fn samples(size: (u32, u32), quarters: [Colour; 4], plane: usize, rest: usize) -> Vec<u8> {
    let (width, height) = plane_size(size, plane);
    let (width, height) = (width as usize, height as usize);
    (0..height)
        .flat_map(|y| {
            let half = if y < height / 2 { 0 } else { 2 };
            let sample = move |right: usize| quarters[half + right].0[plane];
            (0..width)
                .map(move |x| sample(usize::from(x >= width / 2)))
                .chain(std::iter::repeat_n(255, rest))
        })
        .collect()
}

fn assert_close(pixel: [u8; 4], (_, [red, green, blue]): Colour) {
    let expected = [red, green, blue, 255];
    let close = pixel
        .iter()
        .zip(expected)
        .all(|(&is, to)| is.abs_diff(to) <= 3);
    assert!(close, "{pixel:?} is not {expected:?}");
}

fn assert_quarters(pixels: &[Vec<[u8; 4]>], [a, b, c, d]: [Colour; 4]) {
    assert_close(pixels[0][0], a);
    assert_close(pixels[0][63], b);
    assert_close(pixels[35][0], c);
    assert_close(pixels[35][63], d);
}

#[test]
fn each_part_of_a_picture_is_in_its_place_and_its_colour() -> Result<()> {
    let mut window = Window::new((64, 36))?;
    window.show((64, 36), QUARTERS)?;
    assert_quarters(&window.draw()?, QUARTERS);
    Ok(())
}

#[test]
fn a_picture_takes_the_place_of_the_last_one() -> Result<()> {
    let mut window = Window::new((64, 36))?;
    window.show((64, 36), QUARTERS)?;
    let others = [BLUE, BLACK, WHITE, RED];
    window.show((64, 36), others)?;
    assert_quarters(&window.draw()?, others);
    window.show((128, 72), QUARTERS)?;
    assert_quarters(&window.draw()?, QUARTERS);
    Ok(())
}

#[test]
fn the_colour_of_two_pixels_is_that_of_the_left_one() -> Result<()> {
    let mut window = Window::new((64, 36))?;
    let grey = ([126, 128, 128], [128, 128, 128]);
    let red = ([126, 128, 192], [0; 3]);
    window.show((64, 36), [grey, red, grey, red])?;
    let line = &window.draw()?[9];
    // The colour changes from the sample for pixel 30 to that for pixel 32: pixel 31, alone,
    // is half way.
    let red = |x: usize| u32::from(line[x][0]);
    assert!(red(30).abs_diff(red(0)) <= 3, "{line:?}");
    assert!(red(32).abs_diff(red(63)) <= 3, "{line:?}");
    assert!(red(31).abs_diff(red(0).midpoint(red(63))) <= 3, "{line:?}");
    Ok(())
}

/// A picture whose Y, then U and V together, are in one file. The driver that draws on the
/// processor takes a file for a buffer.
fn import(painter: &mut Painter, size: (u32, u32), file: &File, modifier: u64) -> Result<()> {
    let layer = |format, offset| GpuLayer {
        format,
        planes: vec![GpuPlane {
            buffer: file.as_fd(),
            modifier,
            offset,
            pitch: PITCH,
        }],
    };
    let textures = painter.import(size, &[layer(R8, 0), layer(GR88, PITCH * size.1)])?;
    painter.replace(Some(Shown {
        size,
        textures,
        on_gpu: None,
    }));
    Ok(())
}

/// More than a line of the pictures that are imported.
const PITCH: u32 = 256;

#[test]
fn a_picture_is_drawn_from_the_buffer_that_holds_it() -> Result<()> {
    let size = (64, 36);
    let [y, u, v] = [0, 1, 2].map(|plane| samples(size, QUARTERS, plane, 0));
    let together: Vec<u8> = u.iter().zip(&v).flat_map(|(&u, &v)| [u, v]).collect();
    let mut file = tempfile::tempfile_in("/dev/shm")?;
    for line in y.chunks(64).chain(together.chunks(64)) {
        file.write_all(line)?;
        file.write_all(&[255; PITCH as usize - 64])?;
    }

    let mut window = Window::new(size)?;
    import(window.painter()?, size, &file, LINEAR)?;
    assert_quarters(&window.draw()?, QUARTERS);
    Ok(())
}

#[test]
fn a_refused_picture_leaves_the_last_one() -> Result<()> {
    let mut window = Window::new((64, 36))?;
    window.show((64, 36), QUARTERS)?;

    let line = [128; 32];
    let planes = [32, 16, 8].map(|length| MemoryPlane {
        samples: &line[..length],
        pitch: length,
    });
    let painter = window.painter()?;
    assert!(painter.show_memory((32, 1), &planes).is_err());
    // A layout of a GPU's, whether or not the driver can be told of it.
    let file = tempfile::tempfile_in("/dev/shm")?;
    let modifier = 1 << 56 | 1;
    assert!(import(painter, (64, 36), &file, modifier).is_err());
    painter.modifiers = false;
    assert!(import(painter, (64, 36), &file, modifier).is_err());

    assert_quarters(&window.draw()?, QUARTERS);
    Ok(())
}

#[test]
fn a_picture_may_have_an_odd_size() -> Result<()> {
    let mut window = Window::new((63, 35))?;
    window.show((63, 35), [RED; 4])?;
    let pixels = window.draw()?;
    assert_close(pixels[0][62], RED);
    assert_close(pixels[34][62], RED);
    Ok(())
}

#[test]
fn a_picture_of_another_shape_is_in_the_middle_of_black() -> Result<()> {
    let mut window = Window::new((128, 80))?;
    window.show((128, 80), [WHITE; 4])?;
    window.draw()?;
    window.show((64, 36), [WHITE; 4])?;
    let pixels = window.draw()?;
    assert_close(pixels[2][64], BLACK);
    assert_close(pixels[77][64], BLACK);
    assert_close(pixels[5][0], WHITE);
    assert_close(pixels[74][127], WHITE);
    Ok(())
}

#[test]
fn a_picture_is_as_large_as_the_window_takes() {
    assert_eq!(fit((1280, 720), (1280, 720)), [0, 0, 1280, 720]);
    assert_eq!(fit((1280, 720), (1920, 1080)), [0, 0, 1920, 1080]);
    assert_eq!(fit((1280, 720), (1280, 800)), [0, 40, 1280, 720]);
    assert_eq!(fit((640, 480), (1920, 1080)), [240, 0, 1440, 1080]);
}
