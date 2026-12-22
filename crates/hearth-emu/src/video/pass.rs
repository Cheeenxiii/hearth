//! Drawing off screen: the textures that are drawn into and read, and the
//! passes of the original screen, fragment programs that each draw one
//! triangle covering a texture.
#![allow(unsafe_code)]

use std::collections::HashMap;
use std::rc::Rc;

use anyhow::{Context as _, bail};
use glow::HasContext as _;

use super::renderer::saturate;

/// Draws a triangle that covers the viewport from `gl_VertexID`.
pub const VERTEX_SHADER: &str = include_str!("../../shaders/fullscreen.vert");
const PRELUDE: &str = include_str!("../../shaders/prelude.frag");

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

/// A texture that a pass draws into. It is deleted with the target, which
/// must therefore be dropped while the game host's context is current, as it
/// is for the whole life of the game host.
pub struct Target {
    gl: Rc<glow::Context>,
    pub image: Image,
    framebuffer: glow::Framebuffer,
}

impl Target {
    /// # Safety
    /// The context is current.
    pub unsafe fn new(
        gl: &Rc<glow::Context>,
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
            let framebuffer = match gl.create_framebuffer() {
                Ok(framebuffer) => framebuffer,
                Err(error) => {
                    gl.delete_texture(texture);
                    return Err(anyhow::Error::msg(error).context("no framebuffer"));
                }
            };
            let target = Target {
                gl: Rc::clone(gl),
                image: Image { texture, size },
                framebuffer,
            };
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
                bail!("a {size:?} {format:?} target is not a complete framebuffer");
            }
            Ok(target)
        }
    }

    /// Makes what is drawn next go into the whole target.
    ///
    /// # Safety
    /// The context is current.
    pub unsafe fn bind(&self) {
        let (width, height) = self.image.size;
        // SAFETY: guaranteed by the caller.
        unsafe {
            self.gl
                .bind_framebuffer(glow::FRAMEBUFFER, Some(self.framebuffer));
            self.gl.viewport(0, 0, saturate(width), saturate(height));
        }
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        // SAFETY: the context is current on this thread for the life of the
        // game host, which drops its targets before the context, and both
        // objects were made by it.
        unsafe {
            self.gl.delete_framebuffer(self.framebuffer);
            self.gl.delete_texture(self.image.texture);
        }
    }
}

/// A value for a uniform of a pass.
#[derive(Clone, Copy, Debug)]
pub enum Value {
    Float(f32),
    Vec2(f32, f32),
}

/// A fragment program, drawn over a whole target. Its program is deleted
/// with it, under the same condition as a [`Target`].
pub struct Pass {
    gl: Rc<glow::Context>,
    program: glow::Program,
    uniforms: HashMap<String, glow::UniformLocation>,
}

impl Pass {
    /// Compiles the shader made of the prelude and `sources`, in this order.
    ///
    /// # Safety
    /// The context is current.
    pub unsafe fn new(gl: &Rc<glow::Context>, sources: &[&str]) -> anyhow::Result<Pass> {
        let mut fragment = String::from(PRELUDE);
        for source in sources {
            fragment.push('\n');
            fragment.push_str(source);
        }
        // SAFETY: guaranteed by the caller.
        unsafe {
            let program = super::renderer::link(gl, VERTEX_SHADER, &fragment)?;
            let uniforms = (0..gl.get_active_uniforms(program))
                .filter_map(|index| {
                    let name = gl.get_active_uniform(program, index)?.name;
                    let location = gl.get_uniform_location(program, &name)?;
                    Some((name, location))
                })
                .collect();
            Ok(Pass {
                gl: Rc::clone(gl),
                program,
                uniforms,
            })
        }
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
        target: &Target,
        original: (u32, u32),
        inputs: &[(&str, Image)],
        values: &[(&str, Value)],
    ) {
        let gl = &self.gl;
        let sizes = |size: (u32, u32)| {
            let (width, height) = (size.0.max(1) as f32, size.1.max(1) as f32);
            [width, height, 1.0 / width, 1.0 / height]
        };
        // SAFETY: guaranteed by the caller.
        unsafe {
            target.bind();
            gl.use_program(Some(self.program));
            let set_size = |name: &str, size: (u32, u32)| {
                let [w, h, iw, ih] = sizes(size);
                gl.uniform_4_f32(self.uniforms.get(name), w, h, iw, ih);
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
                gl.uniform_1_i32(self.uniforms.get(*name), unit as i32);
            }
            for (name, value) in values {
                let location = self.uniforms.get(*name);
                match *value {
                    Value::Float(x) => gl.uniform_1_f32(location, x),
                    Value::Vec2(x, y) => gl.uniform_2_f32(location, x, y),
                }
            }
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.active_texture(glow::TEXTURE0);
        }
    }
}

impl Drop for Pass {
    fn drop(&mut self) {
        // SAFETY: as for `Target`: the program is the context's own.
        unsafe { self.gl.delete_program(self.program) }
    }
}
