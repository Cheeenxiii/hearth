//! The unlit LCD of a Game Boy Advance: its colours, the slow response of its
//! pixels and, when the picture is large enough, the gaps between them.
#![allow(unsafe_code)]

use anyhow::Context as _;

use super::Scene;
use super::pass::{Filter, Format, Pass, Target, Value, Wrap};
use crate::video::rendering::Lcd as Look;

/// The frames kept: the current one and the three before it, which hold
/// nearly all of the response of the pixels.
const FRAMES: usize = 4;

struct Targets {
    size: (u32, u32),
    /// The frames after the colours were changed, in a ring.
    frames: [Target; FRAMES],
    /// Where the current frame is in `frames`.
    current: usize,
    response: Target,
}

pub struct Lcd {
    colors: Pass,
    response: Pass,
    grid: Pass,
    targets: Option<Targets>,
}

impl Lcd {
    /// # Safety
    /// The context is current.
    pub unsafe fn new(gl: &glow::Context) -> anyhow::Result<Lcd> {
        // SAFETY: guaranteed by the caller.
        unsafe {
            Ok(Lcd {
                colors: Pass::new(
                    gl,
                    &[include_str!("../../../shaders/handheld/gba-color.frag")],
                )?,
                response: Pass::new(
                    gl,
                    &[include_str!(
                        "../../../shaders/motionblur/response-time.frag"
                    )],
                )?,
                grid: Pass::new(gl, &[include_str!("../../../shaders/handheld/lcd3x.frag")])?,
                targets: None,
            })
        }
    }

    /// Draws the LCD's picture into `scene.picture`.
    ///
    /// # Safety
    /// The context is current and the vertex array is bound.
    pub unsafe fn draw(
        &mut self,
        gl: &glow::Context,
        scene: &Scene<'_>,
        look: &Look,
    ) -> anyhow::Result<()> {
        let size = scene.rgb.size;
        // SAFETY: guaranteed by the caller.
        unsafe {
            if self.targets.as_ref().is_none_or(|t| t.size != size) {
                if let Some(old) = self.targets.take() {
                    old.delete(gl);
                }
                let new = || Target::new(gl, size, Format::Rgba8, Filter::Linear, Wrap::Clamp);
                let targets = Targets {
                    size,
                    frames: [new()?, new()?, new()?, new()?],
                    current: 0,
                    response: new()?,
                };
                // The pixels start out as they are, not black.
                for frame in &targets.frames {
                    self.colors
                        .draw(gl, frame, size, &[("Source", scene.rgb)], &[]);
                }
                self.targets = Some(targets);
            }
            let targets = self.targets.as_mut().context("no targets")?;
            if scene.new_frame {
                targets.current = (targets.current + 1) % FRAMES;
                self.colors.draw(
                    gl,
                    &targets.frames[targets.current],
                    size,
                    &[("Source", scene.rgb)],
                    &[],
                );
            }
            let before = |n: usize| targets.frames[(targets.current + FRAMES - n) % FRAMES].image;
            self.response.draw(
                gl,
                &targets.response,
                size,
                &[
                    ("Source", before(0)),
                    ("History1", before(1)),
                    ("History2", before(2)),
                    ("History3", before(3)),
                ],
                &[],
            );
            self.grid.draw(
                gl,
                scene.picture,
                size,
                &[("Source", targets.response.image)],
                &[("grid", Value::Float(f32::from(u8::from(look.grid))))],
            );
        }
        Ok(())
    }

    /// # Safety
    /// The context is current.
    pub unsafe fn delete(self, gl: &glow::Context) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            if let Some(targets) = self.targets {
                targets.delete(gl);
            }
            for pass in [self.colors, self.response, self.grid] {
                pass.delete(gl);
            }
        }
    }
}

impl Targets {
    /// # Safety
    /// The context is current.
    unsafe fn delete(self, gl: &glow::Context) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            for target in self.frames {
                target.delete(gl);
            }
            self.response.delete(gl);
        }
    }
}
