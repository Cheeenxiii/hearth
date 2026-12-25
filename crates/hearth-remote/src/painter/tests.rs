use std::ffi::c_void;
use std::rc::Rc;

use anyhow::{Context as _, Result};
use glow::HasContext as _;
use hearth_decoder::MemoryPlane;
use khronos_egl as egl;

use super::{Painter, fit};

/// `EGL_PLATFORM_SURFACELESS_MESA`.
const PLATFORM_SURFACELESS: egl::Enum = 0x31DD;

/// Draws a picture whose left half is `left` and right half `right`, in Y, U and V, in a window,
/// and gives the pixels of the window, from the top.
fn drawn(
    picture: (u32, u32),
    left: [u8; 3],
    right: [u8; 3],
    window: (u32, u32),
) -> Result<Vec<[u8; 4]>> {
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
                egl::RED_SIZE,
                8,
                egl::NONE,
            ],
        )?
        .context("no configuration")?;
    let context = egl.create_context(
        display,
        config,
        None,
        &[egl::CONTEXT_MAJOR_VERSION, 3, egl::NONE],
    )?;
    let (width, height) = (i32::try_from(window.0)?, i32::try_from(window.1)?);
    let surface = egl.create_pbuffer_surface(
        display,
        config,
        &[egl::WIDTH, width, egl::HEIGHT, height, egl::NONE],
    )?;
    egl.make_current(display, Some(surface), Some(surface), Some(context))?;
    // SAFETY: the context is current until the end of the function, after the painter.
    let gl = Rc::new(unsafe {
        glow::Context::from_loader_function(|name| {
            egl.get_proc_address(name)
                .map_or(std::ptr::null(), |function| function as *const c_void)
        })
    });

    let planes: Vec<(Vec<u8>, usize)> = (0..3)
        .map(|plane| {
            let (width, height) = super::plane_size(picture, plane);
            let (width, height) = (width as usize, height as usize);
            // What is past the end of a line is never drawn.
            let mut line = vec![255; width + 5];
            line[..width / 2].fill(left[plane]);
            line[width / 2..width].fill(right[plane]);
            let mut samples = line.repeat(height);
            samples.truncate(samples.len() - 5);
            (samples, width + 5)
        })
        .collect();
    let planes: Vec<_> = planes
        .iter()
        .map(|(samples, pitch)| MemoryPlane {
            samples,
            pitch: *pitch,
        })
        .collect();

    // SAFETY: as above.
    let mut painter = unsafe { Painter::new(Rc::clone(&gl), display) }?;
    painter.show_memory(picture, &planes)?;
    painter.draw(window)?;
    let mut bytes = vec![0; window.0 as usize * window.1 as usize * 4];
    // SAFETY: the context is current, and the bytes are as many as are written.
    unsafe {
        gl.read_pixels(
            0,
            0,
            width,
            height,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelPackData::Slice(Some(&mut bytes)),
        );
    }
    drop(painter);
    egl.make_current(display, None, None, None)?;
    egl.destroy_surface(display, surface)?;
    egl.destroy_context(display, context)?;
    let pixels: Vec<[u8; 4]> = bytes
        .chunks_exact(4)
        .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]])
        .collect();
    let lines = pixels.chunks(window.0 as usize).rev();
    Ok(lines.flatten().copied().collect())
}

fn assert_close(pixel: [u8; 4], expected: [u8; 3]) {
    let close = pixel
        .iter()
        .zip(expected)
        .all(|(&is, to)| is.abs_diff(to) <= 2);
    assert!(close, "{pixel:?} is not {expected:?}");
}

#[test]
fn the_colours_are_those_of_the_computer() -> Result<()> {
    // Red as Sunshine sends it, and white.
    let pixels = drawn((64, 36), [83, 106, 192], [235, 128, 128], (64, 36))?;
    let line = &pixels[18 * 64..19 * 64];
    assert_close(line[0], [0xc0, 0x30, 0x20]);
    assert_close(line[28], [0xc0, 0x30, 0x20]);
    assert_close(line[36], [255, 255, 255]);
    assert_close(line[63], [255, 255, 255]);
    Ok(())
}

#[test]
fn a_picture_of_another_shape_is_in_the_middle_of_black() -> Result<()> {
    let white = [235, 128, 128];
    let pixels = drawn((64, 36), white, white, (128, 80))?;
    let at = |x: usize, y: usize| pixels[y * 128 + x];
    assert_close(at(64, 2), [0, 0, 0]);
    assert_close(at(64, 77), [0, 0, 0]);
    assert_close(at(0, 5), [255, 255, 255]);
    assert_close(at(127, 74), [255, 255, 255]);
    Ok(())
}

#[test]
fn a_picture_is_as_large_as_the_window_takes() {
    assert_eq!(fit((1280, 720), (1280, 720)), [0, 0, 1280, 720]);
    assert_eq!(fit((1280, 720), (1920, 1080)), [0, 0, 1920, 1080]);
    assert_eq!(fit((1280, 720), (1280, 800)), [0, 40, 1280, 720]);
    assert_eq!(fit((640, 480), (1920, 1080)), [240, 0, 1440, 1080]);
}
