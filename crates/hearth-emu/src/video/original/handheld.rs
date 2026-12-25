//! The LCD of a handheld: its colours, the slow response of its pixels
//! and, when the picture is large enough, the gaps between them.
#![allow(unsafe_code)]

use std::rc::Rc;

use anyhow::Context as _;

use super::Scene;
use crate::video::pass::{Filter, Format, Pass, Target, Value, Wrap};
use crate::video::rendering::{Handheld, Lcd as Look};

/// The frames kept: the current one and the three before it, which hold
/// nearly all of the response of the pixels.
const FRAMES: usize = 4;

struct Targets {
    size: (u32, u32),
    /// The frames after the colours were changed, in a ring.
    frames: [Target; FRAMES],
    /// Where the current frame is in `frames`.
    current: usize,
    /// Frames of the game that passed since `frames` was last drawn into, up
    /// to [`FRAMES`].
    passed: usize,
    response: Target,
}

pub struct Lcd {
    gl: Rc<glow::Context>,
    colors: Pass,
    response: Pass,
    grid: Pass,
    targets: Option<Targets>,
}

impl Lcd {
    /// # Safety
    /// The context is current.
    pub unsafe fn new(gl: &Rc<glow::Context>, handheld: Handheld) -> anyhow::Result<Lcd> {
        let (colors, grid) = match handheld {
            // SameBoy corrects the colours itself, and its greys for the
            // games of the Game Boy need no correction.
            Handheld::GameBoyColor => (
                include_str!("../../../shaders/handheld/copy.frag"),
                include_str!("../../../shaders/handheld/authentic-gbc.frag"),
            ),
            Handheld::GameBoyAdvance => (
                include_str!("../../../shaders/handheld/gba-color.frag"),
                include_str!("../../../shaders/handheld/lcd3x.frag"),
            ),
            // Its colours stay the game's (ADR 0024).
            Handheld::GameGear => (
                include_str!("../../../shaders/handheld/copy.frag"),
                include_str!("../../../shaders/handheld/lcd3x.frag"),
            ),
            Handheld::NintendoDs => (
                include_str!("../../../shaders/handheld/nds-color.frag"),
                include_str!("../../../shaders/handheld/lcd3x.frag"),
            ),
        };
        // SAFETY: guaranteed by the caller.
        unsafe {
            Ok(Lcd {
                gl: Rc::clone(gl),
                colors: Pass::new(gl, &[colors])?,
                response: Pass::new(
                    gl,
                    &[include_str!(
                        "../../../shaders/motionblur/response-time.frag"
                    )],
                )?,
                grid: Pass::new(gl, &[grid])?,
                targets: None,
            })
        }
    }

    /// The pixels move on by one frame of the game.
    pub fn frame_passed(&mut self) {
        if let Some(targets) = &mut self.targets {
            targets.passed = (targets.passed + 1).min(FRAMES);
        }
    }

    /// The pixels take the colours of the latest frame, as after a while
    /// without another.
    pub fn frame_stays(&mut self) {
        if let Some(targets) = &mut self.targets {
            targets.passed = FRAMES;
        }
    }

    /// Draws the LCD's picture into `scene.picture`.
    ///
    /// # Safety
    /// The context is current and the vertex array is bound.
    pub unsafe fn draw(&mut self, scene: &Scene<'_>, look: &Look) -> anyhow::Result<()> {
        let gl = &self.gl;
        let size = scene.rgb.size;
        // SAFETY: guaranteed by the caller.
        unsafe {
            if self.targets.as_ref().is_none_or(|t| t.size != size) {
                self.targets = None;
                let new = || Target::new(gl, size, Format::Rgba8, Filter::Linear, Wrap::Clamp);
                let targets = Targets {
                    size,
                    frames: [new()?, new()?, new()?, new()?],
                    current: 0,
                    passed: 0,
                    response: new()?,
                };
                // The pixels start out as they are, not black.
                for frame in &targets.frames {
                    self.colors.draw(frame, size, &[("Source", scene.rgb)], &[]);
                }
                self.targets = Some(targets);
            }
            let targets = self.targets.as_mut().context("no targets")?;
            for _ in 0..std::mem::take(&mut targets.passed) {
                targets.current = (targets.current + 1) % FRAMES;
                self.colors.draw(
                    &targets.frames[targets.current],
                    size,
                    &[("Source", scene.rgb)],
                    &[],
                );
            }
            let before = |n: usize| targets.frames[(targets.current + FRAMES - n) % FRAMES].image;
            self.response.draw(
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
                scene.picture,
                size,
                &[("Source", targets.response.image)],
                &[("grid", Value::Float(f32::from(u8::from(look.grid))))],
            );
        }
        Ok(())
    }
}
