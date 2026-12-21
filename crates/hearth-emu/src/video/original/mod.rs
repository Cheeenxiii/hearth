//! "Original screen" (ADR 0024): the screen a system was made for, drawn by
//! the GPU between the core's texture and the final draw.
//!
//! The game's frame is decoded into a texture of colours, a chain of passes
//! turns it into the picture as it looked on the television or the LCD, at
//! the size it has on the output, and the game host draws that texture like
//! any other picture. Everything stays on the GPU.
#![allow(unsafe_code)]

mod handheld;
mod pass;
mod television;
mod timing;

use std::time::Duration;

use anyhow::Context as _;

use self::handheld::Lcd;
pub use self::pass::Image;
use self::pass::{Filter, Format, Pass, Target, Wrap};
use self::television::Television;
use self::timing::Capabilities;
use super::renderer::texel_function;
use super::rendering::{self, Inputs, Kind, Level, Rendering};
use crate::libretro::PixelFormat;

/// Frames drawn, and timed, of each level that is measured.
const MEASURED_FRAMES: u32 = 3;
/// The levels that are measured, richest first: the lightest has no
/// composite video and costs about as much as the plain picture.
const MEASURED_LEVELS: [Level; 2] = [Level::Reference, Level::Fast];

/// What the passes of a chain are given.
struct Scene<'a> {
    /// The game's frame as colours.
    rgb: Image,
    /// Where the picture goes.
    picture: &'a Target,
    /// Where the picture's left edge is on the screen, in pixels.
    origin_x: u32,
    /// Whether the core drew `rgb` since the last time it was drawn.
    new_frame: bool,
}

enum Chain {
    Television(Television),
    Lcd(Lcd),
}

struct Targets {
    frame: (u32, u32),
    rgb: Target,
    picture: Target,
}

/// A chain of passes for one screen at one level.
pub struct Original {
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
    fn new(gl: &glow::Context, format: PixelFormat, chain: Chain) -> anyhow::Result<Original> {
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
            decode,
            chain,
            targets: None,
        })
    }

    fn television(
        gl: &glow::Context,
        format: PixelFormat,
        phase_per_scanline: f32,
        level: Level,
    ) -> anyhow::Result<Original> {
        // SAFETY: the context is current on this thread.
        let television = unsafe { Television::new(gl, level, phase_per_scanline)? };
        Original::new(gl, format, Chain::Television(television))
    }

    fn lcd(gl: &glow::Context, format: PixelFormat) -> anyhow::Result<Original> {
        // SAFETY: the context is current on this thread.
        let lcd = unsafe { Lcd::new(gl)? };
        Original::new(gl, format, Chain::Lcd(lcd))
    }

    /// Draws the picture of `frame`, the core's texture, as the screen
    /// showed it, and returns the texture of the result. `new_frame` is
    /// whether the core drew `frame` since the last call.
    ///
    /// The vertex array that draws a triangle from `gl_VertexID` must be
    /// bound.
    pub fn draw(
        &mut self,
        gl: &glow::Context,
        frame: Image,
        new_frame: bool,
        picture: Picture,
        rendering: Rendering,
    ) -> anyhow::Result<Image> {
        // SAFETY: the context is current on this thread, the objects are its
        // own, and the caller bound the vertex array.
        unsafe {
            if self
                .targets
                .as_ref()
                .is_none_or(|t| t.frame != frame.size || t.picture.image.size != picture.size)
            {
                if let Some(old) = self.targets.take() {
                    old.delete(gl);
                }
                self.targets = Some(Targets {
                    frame: frame.size,
                    rgb: Target::new(gl, frame.size, Format::Rgba8, Filter::Linear, Wrap::Clamp)?,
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
                .draw(gl, &targets.rgb, frame.size, &[("frame", frame)], &[]);
            let scene = Scene {
                rgb: targets.rgb.image,
                picture: &targets.picture,
                origin_x: picture.origin_x,
                new_frame,
            };
            match (&mut self.chain, rendering) {
                (Chain::Television(television), Rendering::Television(look)) => {
                    television.draw(gl, &scene, &look)?;
                }
                (Chain::Lcd(lcd), Rendering::Lcd(look)) => lcd.draw(gl, &scene, &look)?,
                _ => anyhow::bail!("the rendering is not one of this screen"),
            }
            Ok(targets.picture.image)
        }
    }

    fn delete(self, gl: &glow::Context) {
        // SAFETY: the context is current on this thread, and the objects are
        // its own.
        unsafe {
            if let Some(targets) = self.targets {
                targets.delete(gl);
            }
            self.decode.delete(gl);
            match self.chain {
                Chain::Television(television) => television.delete(gl),
                Chain::Lcd(lcd) => lcd.delete(gl),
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
            self.rgb.delete(gl);
            self.picture.delete(gl);
        }
    }
}

/// What the game host knows when it settles the rendering.
pub struct Probe<'a> {
    /// The core's texture, with the size of the frame it holds.
    pub frame: Image,
    pub picture: Picture,
    pub inputs: &'a Inputs,
    pub frame_period: Duration,
}

/// The rendering a game keeps for its lifetime.
pub struct Settled {
    pub original: Original,
    /// The television's level; none for a screen that has none.
    pub level: Option<Level>,
}

/// Builds the chain of the game's screen. For a television it measures, on
/// the GPU, what each level takes, and keeps the richest that takes less
/// than a quarter of a frame; a GPU without timer queries gets the fast
/// level, and one without targets of floats the lightest.
///
/// The vertex array that draws a triangle from `gl_VertexID` must be bound.
pub fn settle(
    gl: &glow::Context,
    format: PixelFormat,
    kind: Kind,
    probe: &Probe<'_>,
) -> anyhow::Result<Settled> {
    let Kind::Television { phase_per_scanline } = kind else {
        return Ok(Settled {
            original: Original::lcd(gl, format)?,
            level: None,
        });
    };
    let television = |level| Original::television(gl, format, phase_per_scanline, level);
    let capabilities = Capabilities::of(gl);
    let (level, original) = if !capabilities.float_targets {
        (Level::Lightest, television(Level::Lightest)?)
    } else if !capabilities.timer_queries {
        let level = rendering::level(None, probe.frame_period);
        (level, television(level)?)
    } else {
        let mut candidates = Vec::new();
        let mut measured = Vec::new();
        for level in MEASURED_LEVELS {
            let mut original = television(level)?;
            if let Some(time) = measure(gl, &mut original, level, probe)? {
                measured.push((level, time));
            }
            candidates.push((level, original));
        }
        let level = rendering::level(Some(&measured), probe.frame_period);
        let original = match candidates.iter().position(|(l, _)| *l == level) {
            Some(index) => candidates.swap_remove(index).1,
            None => television(level)?,
        };
        for (_, rejected) in candidates {
            rejected.delete(gl);
        }
        (level, original)
    };
    Ok(Settled {
        original,
        level: Some(level),
    })
}

/// What the GPU takes to draw one frame at `level`, on average, after a
/// first frame that compiles and allocates; none when it cannot tell.
fn measure(
    gl: &glow::Context,
    original: &mut Original,
    level: Level,
    probe: &Probe<'_>,
) -> anyhow::Result<Option<Duration>> {
    let rendering = rendering::choose(probe.inputs, level);
    let mut draw = || original.draw(gl, probe.frame, false, probe.picture, rendering);
    draw()?;
    let mut total = Duration::ZERO;
    for _ in 0..MEASURED_FRAMES {
        let mut failure = None;
        // SAFETY: the context is current on this thread and supports timer
        // queries, which the caller checked; nothing else queries time.
        let time = unsafe {
            timing::time(gl, || {
                failure = draw().err();
            })
        };
        if let Some(error) = failure {
            return Err(error);
        }
        match time {
            Some(time) => total += time,
            None => return Ok(None),
        }
    }
    Ok(Some(total / MEASURED_FRAMES))
}

#[cfg(test)]
mod tests;
