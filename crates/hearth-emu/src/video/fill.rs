//! The blurred fill around the picture.
//!
//! The caller draws the game's frame, scaled to cover the screen, into a
//! copy a fraction of the screen's size; two passes of a separable Gaussian
//! blur smooth it there; the result is scaled back to the screen with linear
//! filtering and darkened. Everything stays on the GPU.
#![allow(unsafe_code)]

use anyhow::Context as _;
use glow::HasContext as _;

use super::renderer::{link, saturate};

/// Standard deviation of the blur, relative to the screen's height
/// (`docs/design/design-system.md`, "Fill blur").
const BLUR_SIGMA: f32 = 0.03;
/// The blur runs on a copy this many times smaller than the screen along
/// each axis ("Fill blur").
const DOWNSAMPLE: u32 = 8;
/// Brightness of the fill ("Fill brightness").
const BRIGHTNESS: f32 = 0.4;

const VERTEX_SHADER: &str = r"#version 300 es
void main() {
    // One triangle covering the viewport.
    vec2 corner = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}
";

const BLUR_SHADER: &str = r"#version 300 es
precision highp float;
precision highp int;
uniform sampler2D source;
uniform ivec2 direction;
uniform float sigma;
out vec4 color;

void main() {
    ivec2 last = textureSize(source, 0) - 1;
    ivec2 p = ivec2(gl_FragCoord.xy);
    int radius = int(ceil(3.0 * sigma));
    vec3 sum = vec3(0.0);
    float total = 0.0;
    for (int i = -radius; i <= radius; i++) {
        float weight = exp(-0.5 * float(i * i) / (sigma * sigma));
        sum += weight * texelFetch(source, clamp(p + direction * i, ivec2(0), last), 0).rgb;
        total += weight;
    }
    color = vec4(sum / total, 1.0);
}
";

const SCALE_SHADER: &str = r"#version 300 es
precision highp float;
uniform sampler2D source;
uniform vec2 screen;
uniform float brightness;
out vec4 color;

void main() {
    color = vec4(texture(source, gl_FragCoord.xy / screen).rgb * brightness, 1.0);
}
";

struct Target {
    texture: glow::Texture,
    framebuffer: glow::Framebuffer,
}

/// The two offscreen images the blur passes alternate between.
struct Targets {
    /// Size of both, in pixels.
    size: (u32, u32),
    /// Receives the covering frame, and the result of the second pass.
    cover: Target,
    scratch: Target,
}

pub struct Fill {
    blur: glow::Program,
    blur_source: Option<glow::UniformLocation>,
    blur_direction: Option<glow::UniformLocation>,
    blur_sigma: Option<glow::UniformLocation>,
    scale: glow::Program,
    scale_source: Option<glow::UniformLocation>,
    scale_screen: Option<glow::UniformLocation>,
    scale_brightness: Option<glow::UniformLocation>,
    targets: Option<Targets>,
}

impl Fill {
    pub fn new(gl: &glow::Context) -> anyhow::Result<Fill> {
        // SAFETY: the context is current on this thread (`Gpu`), and every
        // object created here belongs to it.
        unsafe {
            let blur = link(gl, VERTEX_SHADER, BLUR_SHADER)?;
            let scale = link(gl, VERTEX_SHADER, SCALE_SHADER)?;
            Ok(Fill {
                blur,
                blur_source: gl.get_uniform_location(blur, "source"),
                blur_direction: gl.get_uniform_location(blur, "direction"),
                blur_sigma: gl.get_uniform_location(blur, "sigma"),
                scale,
                scale_source: gl.get_uniform_location(scale, "source"),
                scale_screen: gl.get_uniform_location(scale, "screen"),
                scale_brightness: gl.get_uniform_location(scale, "brightness"),
                targets: None,
            })
        }
    }

    /// Fills the default framebuffer, `screen` pixels large. `cover` draws
    /// the picture scaled to cover the screen into the framebuffer and
    /// viewport that are bound when it runs. The vertex array that draws a
    /// triangle from `gl_VertexID` is bound by the caller.
    pub fn draw(
        &mut self,
        gl: &glow::Context,
        screen: (u32, u32),
        cover: impl FnOnce(),
    ) -> anyhow::Result<()> {
        // The blur's deviation divides by the height: a screen is never empty.
        let screen = (screen.0.max(1), screen.1.max(1));
        let size = (screen.0.div_ceil(DOWNSAMPLE), screen.1.div_ceil(DOWNSAMPLE));
        // SAFETY: the context is current and the objects are its own.
        unsafe {
            let targets = targets_of(&mut self.targets, gl, size)?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(targets.cover.framebuffer));
            gl.viewport(0, 0, saturate(size.0), saturate(size.1));
            // The cover is drawn at the copy's size with bilinear filtering,
            // which skips source pixels when the copy is much smaller; the
            // aliasing that causes is absorbed by the blur, and drawing it
            // there costs a fraction of drawing it at the screen's size.
            cover();

            // The blur's deviation, in pixels of the copy.
            let sigma = BLUR_SIGMA * screen.1 as f32 / DOWNSAMPLE as f32;
            gl.use_program(Some(self.blur));
            gl.uniform_1_i32(self.blur_source.as_ref(), 0);
            gl.uniform_1_f32(self.blur_sigma.as_ref(), sigma);
            gl.active_texture(glow::TEXTURE0);
            for (direction, from, to) in [
                ((1, 0), &targets.cover, &targets.scratch),
                ((0, 1), &targets.scratch, &targets.cover),
            ] {
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(to.framebuffer));
                gl.bind_texture(glow::TEXTURE_2D, Some(from.texture));
                gl.uniform_2_i32(self.blur_direction.as_ref(), direction.0, direction.1);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }

            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.viewport(0, 0, saturate(screen.0), saturate(screen.1));
            gl.use_program(Some(self.scale));
            gl.uniform_1_i32(self.scale_source.as_ref(), 0);
            gl.uniform_2_f32(self.scale_screen.as_ref(), screen.0 as f32, screen.1 as f32);
            gl.uniform_1_f32(self.scale_brightness.as_ref(), BRIGHTNESS);
            gl.bind_texture(glow::TEXTURE_2D, Some(targets.cover.texture));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
        Ok(())
    }
}

/// The targets of `size` kept in `slot`, made again only when the size
/// changed.
///
/// # Safety
/// The context is current.
unsafe fn targets_of<'a>(
    slot: &'a mut Option<Targets>,
    gl: &glow::Context,
    size: (u32, u32),
) -> anyhow::Result<&'a Targets> {
    // SAFETY: guaranteed by the caller.
    unsafe {
        if slot.as_ref().is_none_or(|t| t.size != size) {
            if let Some(old) = slot.take() {
                old.cover.delete(gl);
                old.scratch.delete(gl);
            }
            *slot = Some(Targets {
                size,
                cover: Target::new(gl, size)?,
                scratch: Target::new(gl, size)?,
            });
        }
    }
    slot.as_ref().context("no blur targets")
}

impl Target {
    /// # Safety
    /// The context is current.
    unsafe fn new(gl: &glow::Context, size: (u32, u32)) -> anyhow::Result<Target> {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let texture = gl
                .create_texture()
                .map_err(anyhow::Error::msg)
                .context("no texture")?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            for (parameter, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, parameter, value as i32);
            }
            gl.tex_storage_2d(
                glow::TEXTURE_2D,
                1,
                glow::RGBA8,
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
            if gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                gl.delete_framebuffer(framebuffer);
                gl.delete_texture(texture);
                anyhow::bail!("the blur target is not a complete framebuffer");
            }
            Ok(Target {
                texture,
                framebuffer,
            })
        }
    }

    /// # Safety
    /// The context is current.
    unsafe fn delete(self, gl: &glow::Context) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            gl.delete_framebuffer(self.framebuffer);
            gl.delete_texture(self.texture);
        }
    }
}
