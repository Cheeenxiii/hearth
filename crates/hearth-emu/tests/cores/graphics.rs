//! The rendering context of a core that draws with the GPU, without a window,
//! and what it drew.
#![allow(unsafe_code)]

use anyhow::Context as _;
use glow::HasContext as _;

use crate::games::Rgb;
use crate::libretro::{Core, HardwareFrame};
use crate::machine::Player;
use crate::video::hardware::{Copier, CoreContext, create_texture};
use crate::video::headless::Headless;
use crate::video::layout::Rect;

/// The host's context, current on this thread.
pub struct Graphics {
    context: Headless,
}

impl Graphics {
    /// Gives `core` the context it asked for, if it asked for one. The core must
    /// be dropped first.
    pub fn start(core: &mut Core, player: &mut Player) -> anyhow::Result<Option<Graphics>> {
        let Some(version) = core.hardware_version() else {
            return Ok(None);
        };
        let context = Headless::new()?;
        let (geometry, _) = core.av_info();
        let core_context =
            CoreContext::new(version, (geometry.max_width, geometry.max_height), false)?;
        core.start_hardware(Box::new(core_context), player)?;
        Ok(Some(Graphics { context }))
    }

    /// The pixels of `frame`, row by row from the top, as the host copies them.
    pub fn read(&self, frame: &HardwareFrame) -> anyhow::Result<Vec<Rgb>> {
        let gl = &self.context.gl;
        let (width, height) = frame.size;
        let whole = Rect {
            x: 0,
            y: 0,
            width,
            height,
        };
        let mut pixels = vec![0; width as usize * height as usize * 4];
        // SAFETY: the host's context is current, and `pixels` holds the picture.
        unsafe {
            let texture = create_texture(gl, glow::RGBA8, frame.size)?;
            Copier::new(gl)?.copy(frame, whole, texture)?;
            let framebuffer = gl
                .create_framebuffer()
                .map_err(anyhow::Error::msg)
                .context("no framebuffer")?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            gl.read_pixels(
                0,
                0,
                i32::try_from(width)?,
                i32::try_from(height)?,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut pixels)),
            );
            gl.delete_framebuffer(framebuffer);
            gl.delete_texture(texture);
        }
        let (pixels, _) = pixels.as_chunks::<4>();
        Ok(pixels.iter().map(|&[r, g, b, _]| [r, g, b]).collect())
    }
}
