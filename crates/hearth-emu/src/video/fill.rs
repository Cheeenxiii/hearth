//! The blurred fill around the picture.
//!
//! The caller draws the game's frame, scaled to cover the screen, into a
//! copy a fraction of the screen's size; two passes of a separable Gaussian
//! blur smooth it there; the result is scaled back to the screen with linear
//! filtering and darkened. Everything stays on the GPU.
#![allow(unsafe_code)]

use std::rc::Rc;

use anyhow::Context as _;
use glow::HasContext as _;

use super::pass::{Filter, Format, Target, VERTEX_SHADER, Wrap};
use super::renderer::{link, saturate};

/// Standard deviation of the blur, relative to the screen's height
/// (`docs/design/design-system.md`, "Fill blur").
const BLUR_SIGMA: f32 = 0.03;
/// The blur runs on a copy this many times smaller than the screen along
/// each axis ("Fill blur").
const DOWNSAMPLE: u32 = 8;
/// Brightness of the fill ("Fill brightness").
const BRIGHTNESS: f32 = 0.4;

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

/// The two offscreen images the blur passes alternate between.
struct Targets {
    /// Size of both, in pixels.
    size: (u32, u32),
    /// Receives the covering frame, and the result of the second pass.
    cover: Target,
    scratch: Target,
}

pub struct Fill {
    gl: Rc<glow::Context>,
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
    pub fn new(gl: &Rc<glow::Context>) -> anyhow::Result<Fill> {
        // SAFETY: the context is current on this thread (`Gpu`), and every
        // object created here belongs to it.
        unsafe {
            let blur = link(gl, VERTEX_SHADER, BLUR_SHADER)?;
            let scale = link(gl, VERTEX_SHADER, SCALE_SHADER)?;
            Ok(Fill {
                gl: Rc::clone(gl),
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
    pub fn draw(&mut self, screen: (u32, u32), cover: impl FnOnce()) -> anyhow::Result<()> {
        let gl = &self.gl;
        // The blur's deviation divides by the height: a screen is never empty.
        let screen = (screen.0.max(1), screen.1.max(1));
        let size = (screen.0.div_ceil(DOWNSAMPLE), screen.1.div_ceil(DOWNSAMPLE));
        // SAFETY: the context is current and the objects are its own.
        unsafe {
            if self.targets.as_ref().is_none_or(|t| t.size != size) {
                // The old targets go before the new are made.
                self.targets = None;
                let new = || Target::new(gl, size, Format::Rgba8, Filter::Linear, Wrap::Clamp);
                self.targets = Some(Targets {
                    size,
                    cover: new()?,
                    scratch: new()?,
                });
            }
            let targets = self.targets.as_ref().context("no blur targets")?;
            targets.cover.bind();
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
                to.bind();
                gl.bind_texture(glow::TEXTURE_2D, Some(from.image.texture));
                gl.uniform_2_i32(self.blur_direction.as_ref(), direction.0, direction.1);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }

            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.viewport(0, 0, saturate(screen.0), saturate(screen.1));
            gl.use_program(Some(self.scale));
            gl.uniform_1_i32(self.scale_source.as_ref(), 0);
            gl.uniform_2_f32(self.scale_screen.as_ref(), screen.0 as f32, screen.1 as f32);
            gl.uniform_1_f32(self.scale_brightness.as_ref(), BRIGHTNESS);
            gl.bind_texture(glow::TEXTURE_2D, Some(targets.cover.image.texture));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
        Ok(())
    }
}
