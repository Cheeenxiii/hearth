//! "Original screen" (ADR 0024): the screen a system was made for, drawn by
//! the GPU between the core's texture and the final draw.
//!
//! The game's frame is decoded into a texture of colours, a chain of passes
//! turns it into the picture as it looked on the television or the LCD, at
//! the size it has on the output, and the game host draws that texture like
//! any other picture. Everything stays on the GPU.
#![allow(unsafe_code)]

mod cache;
mod handheld;
mod settle;
mod television;
mod timing;

use std::rc::Rc;

use anyhow::Context as _;

pub use self::cache::Cache;
use self::handheld::Lcd;
pub use self::settle::{Probe, Settled, settle};
use self::television::Television;
use super::pass::{Filter, Format, Image, Pass, Target, Wrap};
use super::renderer::texel_function;
use super::rendering::{self, Handheld, Level, Rendering};
use crate::libretro::FrameFormat;

/// What the passes of a chain are given.
struct Scene<'a> {
    /// The game's frame as colours, a row for each line of the screen.
    rgb: Image,
    /// Where the picture goes.
    picture: &'a Target,
    /// Where the picture's left edge is on the screen, in pixels.
    origin_x: u32,
}

enum Chain {
    Television(Box<Television>),
    Lcd(Box<Lcd>),
}

struct Targets {
    rgb: Target,
    picture: Target,
}

/// A chain of passes for one screen. Its objects belong to the context of
/// the game host and go with it.
pub struct Original {
    gl: Rc<glow::Context>,
    decode: Pass,
    chain: Chain,
    targets: Option<Targets>,
}

/// Where the picture goes on the output.
#[derive(Clone, Copy, Debug)]
pub struct Picture {
    /// Its size in pixels.
    pub size: (u32, u32),
    /// Where its left edge is on the screen, in pixels.
    pub origin_x: u32,
}

impl Original {
    fn new(gl: &Rc<glow::Context>, format: FrameFormat, chain: Chain) -> anyhow::Result<Original> {
        // SAFETY: the context is current on this thread, and every object
        // created here belongs to it.
        let decode = unsafe {
            Pass::new(
                gl,
                &[
                    texel_function(format),
                    include_str!("../../../shaders/decode.frag"),
                ],
            )?
        };
        Ok(Original {
            gl: Rc::clone(gl),
            decode,
            chain,
            targets: None,
        })
    }

    fn television(
        gl: &Rc<glow::Context>,
        format: FrameFormat,
        phase_per_scanline: f32,
        level: Level,
    ) -> anyhow::Result<Original> {
        // SAFETY: the context is current on this thread.
        let television = unsafe { Television::new(gl, level, phase_per_scanline)? };
        Original::new(gl, format, Chain::Television(Box::new(television)))
    }

    fn lcd(
        gl: &Rc<glow::Context>,
        format: FrameFormat,
        handheld: Handheld,
    ) -> anyhow::Result<Original> {
        // SAFETY: the context is current on this thread.
        let lcd = unsafe { Lcd::new(gl, handheld)? };
        Original::new(gl, format, Chain::Lcd(Box::new(lcd)))
    }

    /// The game drew a frame, or kept the one it had for another.
    pub fn frame_passed(&mut self) {
        match &mut self.chain {
            Chain::Lcd(lcd) => lcd.frame_passed(),
            Chain::Television(_) => {}
        }
    }

    /// The game is paused on its latest frame.
    pub fn frame_stays(&mut self) {
        match &mut self.chain {
            Chain::Lcd(lcd) => lcd.frame_stays(),
            Chain::Television(_) => {}
        }
    }

    /// Draws the picture of `frame`, the core's texture, as the screen
    /// showed it, and returns the texture of the result.
    ///
    /// The vertex array that draws a triangle from `gl_VertexID` must be
    /// bound.
    pub fn draw(
        &mut self,
        frame: Image,
        picture: Picture,
        rendering: Rendering,
    ) -> anyhow::Result<Image> {
        let gl = &self.gl;
        let lines = match self.chain {
            Chain::Television(_) => rendering::scanlines(frame.size.1),
            Chain::Lcd(_) => frame.size.1,
        };
        let size = (frame.size.0, lines);
        // SAFETY: the context is current on this thread, the objects are its
        // own, and the caller bound the vertex array.
        unsafe {
            if self
                .targets
                .as_ref()
                .is_none_or(|t| t.rgb.image.size != size || t.picture.image.size != picture.size)
            {
                // The old targets go before the new are made.
                self.targets = None;
                self.targets = Some(Targets {
                    rgb: Target::new(gl, size, Format::Rgba8, Filter::Linear, Wrap::Clamp)?,
                    picture: Target::new(
                        gl,
                        picture.size,
                        Format::Rgba8,
                        Filter::Linear,
                        Wrap::Clamp,
                    )?,
                });
            }
            let targets = self.targets.as_ref().context("no targets")?;
            self.decode
                .draw(&targets.rgb, size, &[("frame", frame)], &[]);
            let scene = Scene {
                rgb: targets.rgb.image,
                picture: &targets.picture,
                origin_x: picture.origin_x,
            };
            match (&mut self.chain, rendering) {
                (Chain::Television(television), Rendering::Television(look)) => {
                    television.draw(&scene, &look)?;
                }
                (Chain::Lcd(lcd), Rendering::Lcd(look)) => lcd.draw(&scene, &look)?,
                _ => anyhow::bail!("the rendering is not one of this screen"),
            }
            Ok(targets.picture.image)
        }
    }
}

#[cfg(test)]
mod tests;
