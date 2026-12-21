//! The passes of the original screen: a fragment program that draws one
//! triangle covering a texture, and the textures that passes read and write.
#![allow(unsafe_code)]

use anyhow::{Context as _, bail};
use glow::HasContext as _;

use crate::video::renderer::saturate;

const VERTEX_SHADER: &str = include_str!("../../../shaders/fullscreen.vert");
const PRELUDE: &str = include_str!("../../../shaders/prelude.frag");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Rgba8,
    /// Needs `EXT_color_buffer_float` or `EXT_color_buffer_half_float`.
    Rgba16F,
}

impl Format {
    fn internal(self) -> u32 {
        match self {
            Format::Rgba8 => glow::RGBA8,
            Format::Rgba16F => glow::RGBA16F,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Nearest,
    Linear,
}

impl Filter {
    fn parameter(self) -> i32 {
        match self {
            Filter::Nearest => glow::NEAREST as i32,
            Filter::Linear => glow::LINEAR as i32,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrap {
    Clamp,
    Repeat,
}

impl Wrap {
    fn parameter(self) -> i32 {
        match self {
            Wrap::Clamp => glow::CLAMP_TO_EDGE as i32,
            Wrap::Repeat => glow::REPEAT as i32,
        }
    }
}

/// A texture that a pass reads, and the part of it that holds a picture.
#[derive(Clone, Copy, Debug)]
pub struct Image {
    pub texture: glow::Texture,
    /// In pixels.
    pub size: (u32, u32),
}

/// A texture that a pass draws into.
pub struct Target {
    pub image: Image,
    framebuffer: glow::Framebuffer,
}

impl Target {
    /// # Safety
    /// The context is current.
    pub unsafe fn new(
        gl: &glow::Context,
        size: (u32, u32),
        format: Format,
        filter: Filter,
        wrap: Wrap,
    ) -> anyhow::Result<Target> {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let texture = gl
                .create_texture()
                .map_err(anyhow::Error::msg)
                .context("no texture")?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            for (parameter, value) in [
                (glow::TEXTURE_MIN_FILTER, filter.parameter()),
                (glow::TEXTURE_MAG_FILTER, filter.parameter()),
                (glow::TEXTURE_WRAP_S, wrap.parameter()),
                (glow::TEXTURE_WRAP_T, wrap.parameter()),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, parameter, value);
            }
            gl.tex_storage_2d(
                glow::TEXTURE_2D,
                1,
                format.internal(),
                saturate(size.0),
                saturate(size.1),
            );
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
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if status != glow::FRAMEBUFFER_COMPLETE {
                gl.delete_framebuffer(framebuffer);
                gl.delete_texture(texture);
                bail!("a {size:?} {format:?} target is not a complete framebuffer");
            }
            Ok(Target {
                image: Image { texture, size },
                framebuffer,
            })
        }
    }

    /// # Safety
    /// The context is current.
    pub unsafe fn delete(self, gl: &glow::Context) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            gl.delete_framebuffer(self.framebuffer);
            gl.delete_texture(self.image.texture);
        }
    }
}

/// A value for a uniform of a pass.
#[derive(Clone, Copy, Debug)]
pub enum Value {
    Float(f32),
    Vec2(f32, f32),
}

/// A fragment program, drawn over a whole target.
pub struct Pass {
    program: glow::Program,
}

impl Pass {
    /// Compiles the shader made of the prelude and `sources`, in this order.
    ///
    /// # Safety
    /// The context is current.
    pub unsafe fn new(gl: &glow::Context, sources: &[&str]) -> anyhow::Result<Pass> {
        let mut fragment = String::from(PRELUDE);
        for source in sources {
            fragment.push('\n');
            fragment.push_str(source);
        }
        // SAFETY: guaranteed by the caller.
        let program = unsafe { crate::video::renderer::link(gl, VERTEX_SHADER, &fragment)? };
        Ok(Pass { program })
    }

    /// Draws into `target`. `inputs` are bound to consecutive texture units
    /// under their names; the first gives `SourceSize`. `original` is the
    /// size of the picture the whole chain works on.
    ///
    /// # Safety
    /// The context is current, and the vertex array that draws a triangle
    /// from `gl_VertexID` is bound.
    pub unsafe fn draw(
        &self,
        gl: &glow::Context,
        target: &Target,
        original: (u32, u32),
        inputs: &[(&str, Image)],
        values: &[(&str, Value)],
    ) {
        let sizes = |size: (u32, u32)| {
            let (width, height) = (size.0.max(1) as f32, size.1.max(1) as f32);
            [width, height, 1.0 / width, 1.0 / height]
        };
        // SAFETY: guaranteed by the caller.
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target.framebuffer));
            gl.viewport(
                0,
                0,
                saturate(target.image.size.0),
                saturate(target.image.size.1),
            );
            gl.use_program(Some(self.program));
            let set_size = |name: &str, size: (u32, u32)| {
                let location = gl.get_uniform_location(self.program, name);
                let [w, h, iw, ih] = sizes(size);
                gl.uniform_4_f32(location.as_ref(), w, h, iw, ih);
            };
            set_size(
                "SourceSize",
                inputs.first().map_or((1, 1), |(_, image)| image.size),
            );
            set_size("OriginalSize", original);
            set_size("OutputSize", target.image.size);
            for (unit, (name, image)) in (0u32..).zip(inputs) {
                gl.active_texture(glow::TEXTURE0 + unit);
                gl.bind_texture(glow::TEXTURE_2D, Some(image.texture));
                let location = gl.get_uniform_location(self.program, name);
                gl.uniform_1_i32(location.as_ref(), unit as i32);
            }
            for (name, value) in values {
                let location = gl.get_uniform_location(self.program, name);
                match *value {
                    Value::Float(x) => gl.uniform_1_f32(location.as_ref(), x),
                    Value::Vec2(x, y) => gl.uniform_2_f32(location.as_ref(), x, y),
                }
            }
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.active_texture(glow::TEXTURE0);
        }
    }

    /// # Safety
    /// The context is current.
    pub unsafe fn delete(self, gl: &glow::Context) {
        // SAFETY: guaranteed by the caller.
        unsafe { gl.delete_program(self.program) }
    }
}
