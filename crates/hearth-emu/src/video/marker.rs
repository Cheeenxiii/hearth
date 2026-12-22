//! The mark of the stylus on a touch screen: a ring, and a disc while it
//! touches.
#![allow(unsafe_code)]

use std::rc::Rc;

use anyhow::Context as _;
use glow::HasContext as _;

use super::layout::Rect;
use super::pass::VERTEX_SHADER;
use super::renderer::{link, saturate};
use crate::touch::Mark;

/// The mark's radius in heights of the picture, and the least one, in pixels,
/// at which it is still a ring (chosen by eye; unverified on real displays).
const RADIUS: f32 = 0.03;
const MIN_RADIUS: f32 = 6.0;

/// White with a dark edge, to be seen on any picture.
const FRAGMENT_SHADER: &str = r"#version 300 es
precision highp float;
uniform vec2 centre;
uniform float radius;
uniform bool filled;
out vec4 color;

void main() {
    float d = length(gl_FragCoord.xy - centre) / radius;
    float soft = 1.0 / radius;
    float outside = 1.0 - smoothstep(1.0 - soft, 1.0, d);
    float hole = filled ? 0.0 : 1.0 - smoothstep(0.5 - soft, 0.5, d);
    float white = 1.0 - smoothstep(0.8 - soft, 0.8, d);
    if (!filled)
        white *= smoothstep(0.65 - soft, 0.65, d);
    float alpha = outside * (1.0 - hole);
    color = vec4(vec3(white * alpha), alpha);
}
";

pub struct Marker {
    gl: Rc<glow::Context>,
    program: glow::Program,
    centre: Option<glow::UniformLocation>,
    radius: Option<glow::UniformLocation>,
    filled: Option<glow::UniformLocation>,
    vertex_array: glow::VertexArray,
}

impl Marker {
    pub fn new(gl: &Rc<glow::Context>) -> anyhow::Result<Marker> {
        // SAFETY: the context is current on this thread, and every object
        // created here belongs to it.
        unsafe {
            let program = link(gl, VERTEX_SHADER, FRAGMENT_SHADER)?;
            Ok(Marker {
                program,
                centre: gl.get_uniform_location(program, "centre"),
                radius: gl.get_uniform_location(program, "radius"),
                filled: gl.get_uniform_location(program, "filled"),
                vertex_array: gl
                    .create_vertex_array()
                    .map_err(anyhow::Error::msg)
                    .context("no vertex array")?,
                gl: Rc::clone(gl),
            })
        }
    }

    /// Draws `mark` over `picture`, on the surface of `height` pixels that is
    /// bound.
    pub fn draw(&self, height: u32, picture: Rect, mark: Mark) {
        let gl = &self.gl;
        let radius = (picture.height as f32 * RADIUS).max(MIN_RADIUS);
        let x = f64::from(picture.x) + mark.at.0 * f64::from(picture.width);
        let y = f64::from(picture.y) + mark.at.1 * f64::from(picture.height);
        // GL counts rows from the bottom of the surface.
        let y = f64::from(height) - y;
        let reach = f64::from(radius.ceil());
        // SAFETY: the context is current and the objects are its own.
        unsafe {
            gl.bind_vertex_array(Some(self.vertex_array));
            gl.viewport(
                (x - reach).floor() as i32,
                (y - reach).floor() as i32,
                2 * reach as i32 + 1,
                2 * reach as i32 + 1,
            );
            // What sticks out of the picture is not on the console's screen.
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(
                saturate(picture.x),
                saturate(height.saturating_sub(picture.bottom())),
                saturate(picture.width),
                saturate(picture.height),
            );
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.use_program(Some(self.program));
            gl.uniform_2_f32(self.centre.as_ref(), x as f32, y as f32);
            gl.uniform_1_f32(self.radius.as_ref(), radius);
            gl.uniform_1_i32(self.filled.as_ref(), i32::from(mark.touches));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.disable(glow::BLEND);
            gl.disable(glow::SCISSOR_TEST);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::headless::Headless;
    use crate::video::pass::{Filter, Format, Target, Wrap};

    const SIZE: (u32, u32) = (640, 480);
    const PICTURE: Rect = Rect {
        x: 40,
        y: 30,
        width: 560,
        height: 400,
    };
    /// Of the mark on this picture.
    const REACH: i32 = 12;

    /// The brightness of the pixel (`x`, `y`) from the top left corner, of
    /// `mark` drawn on grey.
    fn drawn(mark: Mark, points: &[(i32, i32)]) -> anyhow::Result<Vec<u8>> {
        let headless = Headless::new()?;
        let gl = &headless.gl;
        let marker = Marker::new(gl)?;
        // SAFETY: the context is current and the objects are its own.
        unsafe {
            let target = Target::new(gl, SIZE, Format::Rgba8, Filter::Nearest, Wrap::Clamp)?;
            target.bind();
            gl.clear_color(0.5, 0.5, 0.5, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            marker.draw(SIZE.1, PICTURE, mark);
            points
                .iter()
                .map(|&(x, y)| {
                    let mut pixel = [0; 4];
                    gl.read_pixels(
                        x,
                        SIZE.1 as i32 - 1 - y,
                        1,
                        1,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelPackData::Slice(Some(&mut pixel)),
                    );
                    Ok(pixel[0])
                })
                .collect()
        }
    }

    #[test]
    fn the_mark_is_a_ring_and_a_disc_while_it_touches() -> anyhow::Result<()> {
        let (x, y) = (40 + 140, 30 + 300);
        let points = [(x, y), (x + 8, y), (x, y - 8), (x + REACH + 2, y)];
        for (touches, centre) in [(false, 128), (true, 255)] {
            let mark = Mark {
                at: (0.25, 0.75),
                touches,
            };
            let pixels = drawn(mark, &points)?;
            assert!(pixels[0].abs_diff(centre) <= 1, "{pixels:?}");
            assert!(pixels[1] > 200 && pixels[2] > 200, "{pixels:?}");
            assert!(pixels[3].abs_diff(128) <= 1, "{pixels:?}");
        }
        Ok(())
    }

    #[test]
    fn the_mark_does_not_leave_the_picture() -> anyhow::Result<()> {
        let mark = Mark {
            at: (0.0, 0.0),
            touches: true,
        };
        let pixels = drawn(mark, &[(39, 32), (42, 29), (42, 32)])?;
        assert!(pixels[0].abs_diff(128) <= 1 && pixels[1].abs_diff(128) <= 1);
        assert!(pixels[2] > 200, "{pixels:?}");
        Ok(())
    }
}
