//! The television: composite video, then a tube whose look depends on the
//! level (ADR 0024).
#![allow(unsafe_code)]

use std::rc::Rc;

use anyhow::Context as _;

use super::Scene;
use super::pass::{Filter, Format, Image, Pass, Target, Value, Wrap};
use crate::video::rendering::{Level, Mask, Scanlines, Television as Look};
use crate::video::screen::Subpixel;

/// A colorburst cycle takes this many samples of the signal, so that the
/// filters that remove the carrier are whole numbers of samples wide.
const SAMPLES_PER_CYCLE: u32 = 4;
/// The width of the signal: the picture, 47.7 µs of a line, is 170 2/3
/// colorburst cycles long, on the NES and the Mega Drive alike, whatever the
/// width of the game's picture.
const SIGNAL_WIDTH: u32 = 683;
/// Oversampling of the mask's stripes before they are brought to pixels:
/// enough for a stripe to be an exact number of texels (chosen).
const MASK_OVERSAMPLING: u32 = 16;
/// How much of the picture the mask darkens: the default of cathode-retro's
/// `mask_intens` (slang-shaders, `crt/shaders/cathode-retro/slang_params.inc`).
const MASK_STRENGTH: f32 = 0.4;
/// Strength of the scanlines of the reference tube: the default of
/// cathode-retro's `scan_intens` for crisp ones; the soft ones of a built-in
/// panel are tuned by eye (unverified on real displays).
const SCANLINE_STRENGTH: (f32, f32) = (0.4, 0.25);
/// Shape of the beam of the fast tube, at its centre and at its edges: the
/// defaults of crt-guest-advanced's `scanline1` and `scanline2` (6.0, 8.0)
/// for crisp scanlines; the soft ones are tuned by eye (unverified on real
/// displays).
const BEAM_SHAPES: ((f32, f32), (f32, f32)) = ((6.0, 8.0), (3.5, 5.0));
/// Thinness of the scanlines of the lightest tube, the parameter
/// `SCANLINE_THINNESS` of crt-lottes-fast, whose range is 0 to 1: its default
/// of 0.5 for crisp scanlines, which keeps them about as deep as those of the
/// other tubes; the soft value is tuned by eye (unverified on real displays).
const SCANLINE_THINNESS: (f32, f32) = (0.5, 0.25);
/// The power that the luminance is raised to in the copy that makes the glow:
/// the value Cathode-Retro gives (RGBToCRT.h). The slang port defaults to 1,
/// which makes dim parts glow.
const GLOW_COLOR_POWER: f32 = 1.3;
/// The size of the bloom of the fast tube, which is fixed in the preset
/// whatever the output: `absolute` 640 by 480 in crt-guest-advanced-fast.slangp.
const BLOOM_SIZE: (u32, u32) = (640, 480);

/// The crisp value of a pair, or the soft one.
fn pick<T>(soft: bool, (crisp, soft_value): (T, T)) -> T {
    if soft { soft_value } else { crisp }
}

/// The look of the stripes of the mask, for the passes.
struct Stripes {
    /// Width of a stripe in output pixels; zero when there is no mask.
    width: u32,
    bgr: bool,
}

impl Stripes {
    fn of(mask: Mask) -> Stripes {
        match mask {
            Mask::None => Stripes {
                width: 0,
                bgr: false,
            },
            Mask::Subpixels(order) => Stripes {
                width: 1,
                bgr: order == Subpixel::HorizontalBgr,
            },
            Mask::Stripes(width) => Stripes { width, bgr: false },
        }
    }
}

/// The passes that turn the picture into a composite signal and back.
struct Composite {
    encode: Pass,
    separate: Pass,
    modulate: Pass,
    decode: Pass,
    filter: Pass,
}

impl Composite {
    /// # Safety
    /// The context is current.
    unsafe fn new(gl: &Rc<glow::Context>) -> anyhow::Result<Composite> {
        let box_filter = include_str!("../../../shaders/cathode-retro/box-filter.glsl");
        // SAFETY: guaranteed by the caller.
        unsafe {
            Ok(Composite {
                encode: Pass::new(
                    gl,
                    &[include_str!(
                        "../../../shaders/cathode-retro/rgb-to-composite.frag"
                    )],
                )?,
                separate: Pass::new(
                    gl,
                    &[
                        box_filter,
                        include_str!("../../../shaders/cathode-retro/composite-to-svideo.frag"),
                    ],
                )?,
                modulate: Pass::new(
                    gl,
                    &[include_str!(
                        "../../../shaders/cathode-retro/svideo-to-modulated-chroma.frag"
                    )],
                )?,
                decode: Pass::new(
                    gl,
                    &[
                        box_filter,
                        include_str!("../../../shaders/cathode-retro/svideo-to-rgb.frag"),
                    ],
                )?,
                filter: Pass::new(
                    gl,
                    &[include_str!(
                        "../../../shaders/cathode-retro/filter-rgb.frag"
                    )],
                )?,
            })
        }
    }
}

/// The images of the composite signal, scanlines as rows.
struct Signal {
    composite: Target,
    svideo: Target,
    chroma: Target,
    decoded: Target,
    /// The decoded picture, softened: what the tube is given.
    picture: Target,
}

impl Signal {
    /// # Safety
    /// The context is current.
    unsafe fn new(gl: &Rc<glow::Context>, scanlines: u32) -> anyhow::Result<Signal> {
        let size = (SIGNAL_WIDTH, scanlines);
        let target = || {
            // SAFETY: guaranteed by the caller.
            unsafe { Target::new(gl, size, Format::Rgba16F, Filter::Linear, Wrap::Clamp) }
        };
        Ok(Signal {
            composite: target()?,
            svideo: target()?,
            chroma: target()?,
            decoded: target()?,
            picture: target()?,
        })
    }

    /// Draws the picture of the game as a composite signal and back.
    ///
    /// # Safety
    /// The context is current and the vertex array is bound.
    unsafe fn draw(&self, passes: &Composite, rgb: Image, phase_per_scanline: f32) {
        let cycle = Value::Float(SAMPLES_PER_CYCLE as f32);
        let phase = Value::Float(phase_per_scanline);
        let original = rgb.size;
        // SAFETY: guaranteed by the caller.
        unsafe {
            passes.encode.draw(
                &self.composite,
                original,
                &[("Source", rgb)],
                &[("samplesPerCycle", cycle), ("phaseIncrement", phase)],
            );
            passes.separate.draw(
                &self.svideo,
                original,
                &[("Source", self.composite.image)],
                &[("samplesPerCycle", cycle)],
            );
            passes.modulate.draw(
                &self.chroma,
                original,
                &[("Source", self.svideo.image)],
                &[("samplesPerCycle", cycle), ("phaseIncrement", phase)],
            );
            passes.decode.draw(
                &self.decoded,
                original,
                &[
                    ("Source", self.svideo.image),
                    ("ModulatedChroma", self.chroma.image),
                ],
                &[("samplesPerCycle", cycle)],
            );
            passes.filter.draw(
                &self.picture,
                original,
                &[("Source", self.decoded.image)],
                &[],
            );
        }
    }
}

/// cathode-retro's own tube: scanlines, mask and the glow of a reduced
/// copy of the picture.
struct Reference {
    reduce: Pass,
    blur: Pass,
    masks: Pass,
    tile: Pass,
    crt: Pass,
}

struct ReferenceTargets {
    /// The picture at twice the width of the glow, then at its width.
    reduced: [Target; 2],
    blurred: [Target; 2],
    /// One period of the mask, many texels to a stripe.
    mask: Target,
    /// One period of the mask at the size of the output's pixels.
    tile: Target,
}

impl Reference {
    /// # Safety
    /// The context is current.
    unsafe fn new(gl: &Rc<glow::Context>) -> anyhow::Result<Reference> {
        // SAFETY: guaranteed by the caller.
        unsafe {
            Ok(Reference {
                reduce: Pass::new(
                    gl,
                    &[include_str!(
                        "../../../shaders/cathode-retro/downsample.frag"
                    )],
                )?,
                blur: Pass::new(
                    gl,
                    &[include_str!(
                        "../../../shaders/cathode-retro/gaussian-blur.frag"
                    )],
                )?,
                masks: Pass::new(
                    gl,
                    &[include_str!(
                        "../../../shaders/cathode-retro/generate-masks.frag"
                    )],
                )?,
                tile: Pass::new(
                    gl,
                    &[include_str!(
                        "../../../shaders/cathode-retro/generate-screen-texture.frag"
                    )],
                )?,
                crt: Pass::new(
                    gl,
                    &[include_str!(
                        "../../../shaders/cathode-retro/rgb-to-crt.frag"
                    )],
                )?,
            })
        }
    }
}

impl ReferenceTargets {
    /// # Safety
    /// The context is current.
    unsafe fn new(
        gl: &Rc<glow::Context>,
        rgb: (u32, u32),
        picture: (u32, u32),
        stripes: &Stripes,
        pass: &Reference,
    ) -> anyhow::Result<ReferenceTargets> {
        let new = |size, filter, wrap| {
            // SAFETY: guaranteed by the caller.
            unsafe { Target::new(gl, size, Format::Rgba8, filter, wrap) }
        };
        // As Cathode-Retro sizes it (RGBToCRT.h): a texel as tall as a
        // scanline and, on the screen, as wide.
        let aspect = picture.0 as f32 / picture.1.max(1) as f32;
        let size = (((rgb.1 as f32 * aspect).round() as u32).max(1), rgb.1);
        let reduced = [
            new((2 * size.0, size.1), Filter::Linear, Wrap::Clamp)?,
            new(size, Filter::Linear, Wrap::Clamp)?,
        ];
        let blurred = [
            new(size, Filter::Linear, Wrap::Clamp)?,
            new(size, Filter::Linear, Wrap::Clamp)?,
        ];
        let period = 6 * stripes.width.max(1);
        let targets = ReferenceTargets {
            reduced,
            blurred,
            mask: new(
                (period * MASK_OVERSAMPLING, 1),
                Filter::Linear,
                Wrap::Repeat,
            )?,
            tile: new((period, 1), Filter::Nearest, Wrap::Clamp)?,
        };
        // SAFETY: guaranteed by the caller.
        unsafe {
            pass.masks
                .draw(&targets.mask, targets.mask.image.size, &[], &[]);
            pass.tile.draw(
                &targets.tile,
                targets.tile.image.size,
                &[("Mask", targets.mask.image)],
                &[("bgr", Value::Float(f32::from(u8::from(stripes.bgr))))],
            );
        }
        Ok(targets)
    }

    /// Draws the glow of `picture`.
    ///
    /// # Safety
    /// The context is current and the vertex array is bound.
    unsafe fn diffuse(&self, pass: &Reference, picture: Image) -> Image {
        let mut source = picture;
        for (target, color_power) in self.reduced.iter().zip([GLOW_COLOR_POWER, 1.0]) {
            // SAFETY: guaranteed by the caller.
            unsafe {
                pass.reduce.draw(
                    target,
                    picture.size,
                    &[("Source", source)],
                    &[
                        ("direction", Value::Vec2(1.0, 0.0)),
                        ("colorPower", Value::Float(color_power)),
                    ],
                );
            }
            source = target.image;
        }
        for (target, direction) in self.blurred.iter().zip([(1.0, 0.0), (0.0, 1.0)]) {
            // SAFETY: guaranteed by the caller.
            unsafe {
                pass.blur.draw(
                    target,
                    picture.size,
                    &[("Source", source)],
                    &[("direction", Value::Vec2(direction.0, direction.1))],
                );
            }
            source = target.image;
        }
        source
    }
}

/// crt-guest-advanced, fast variant.
struct Fast {
    linearize: Pass,
    filter: Pass,
    bloom_horizontal: Pass,
    bloom_vertical: Pass,
    scanlines: Pass,
    mask: Pass,
}

struct FastTargets {
    linear: Target,
    filtered: Target,
    bloom_horizontal: Target,
    bloom: Target,
    scanlines: Target,
}

impl Fast {
    /// # Safety
    /// The context is current.
    unsafe fn new(gl: &Rc<glow::Context>) -> anyhow::Result<Fast> {
        // SAFETY: guaranteed by the caller.
        unsafe {
            Ok(Fast {
                linearize: Pass::new(
                    gl,
                    &[include_str!("../../../shaders/guest/fast-linearize.frag")],
                )?,
                filter: Pass::new(
                    gl,
                    &[include_str!("../../../shaders/guest/fast-pass1.frag")],
                )?,
                bloom_horizontal: Pass::new(
                    gl,
                    &[include_str!(
                        "../../../shaders/guest/fast-bloom-horizontal.frag"
                    )],
                )?,
                bloom_vertical: Pass::new(
                    gl,
                    &[include_str!(
                        "../../../shaders/guest/fast-bloom-vertical.frag"
                    )],
                )?,
                scanlines: Pass::new(
                    gl,
                    &[include_str!("../../../shaders/guest/fast-pass2.frag")],
                )?,
                mask: Pass::new(
                    gl,
                    &[include_str!(
                        "../../../shaders/guest/fast-deconvergence.frag"
                    )],
                )?,
            })
        }
    }
}

impl FastTargets {
    /// # Safety
    /// The context is current.
    unsafe fn new(
        gl: &Rc<glow::Context>,
        signal: (u32, u32),
        picture: (u32, u32),
    ) -> anyhow::Result<FastTargets> {
        let new = |size| {
            // SAFETY: guaranteed by the caller.
            unsafe { Target::new(gl, size, Format::Rgba16F, Filter::Linear, Wrap::Clamp) }
        };
        Ok(FastTargets {
            linear: new(signal)?,
            filtered: new((picture.0, signal.1))?,
            bloom_horizontal: new((BLOOM_SIZE.0, signal.1))?,
            bloom: new(BLOOM_SIZE)?,
            scanlines: new(picture)?,
        })
    }
}

enum Tube {
    Reference(Reference),
    Fast(Fast),
    /// crt-lottes-fast, without composite video.
    Lightest(Pass),
}

enum TubeTargets {
    Reference(ReferenceTargets),
    Fast(FastTargets),
    Lightest,
}

/// What the targets were made for.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    rgb: (u32, u32),
    picture: (u32, u32),
    stripes: (u32, bool),
}

struct Targets {
    key: Key,
    signal: Option<Signal>,
    tube: TubeTargets,
}

pub struct Television {
    gl: Rc<glow::Context>,
    composite: Option<Composite>,
    tube: Tube,
    phase_per_scanline: f32,
    targets: Option<Targets>,
}

impl Television {
    /// # Safety
    /// The context is current.
    pub unsafe fn new(
        gl: &Rc<glow::Context>,
        level: Level,
        phase_per_scanline: f32,
    ) -> anyhow::Result<Television> {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let (composite, tube) = match level {
                Level::Reference => (
                    Some(Composite::new(gl)?),
                    Tube::Reference(Reference::new(gl)?),
                ),
                Level::Fast => (Some(Composite::new(gl)?), Tube::Fast(Fast::new(gl)?)),
                Level::Lightest => (
                    None,
                    Tube::Lightest(Pass::new(
                        gl,
                        &[include_str!("../../../shaders/lottes/crt-lottes-fast.frag")],
                    )?),
                ),
            };
            Ok(Television {
                gl: Rc::clone(gl),
                composite,
                tube,
                phase_per_scanline,
                targets: None,
            })
        }
    }

    /// Draws the television's picture into `scene.picture`.
    ///
    /// # Safety
    /// The context is current and the vertex array is bound.
    pub unsafe fn draw(&mut self, scene: &Scene<'_>, look: &Look) -> anyhow::Result<()> {
        let stripes = Stripes::of(look.mask);
        let key = Key {
            rgb: scene.rgb.size,
            picture: scene.picture.image.size,
            stripes: (stripes.width, stripes.bgr),
        };
        // SAFETY: guaranteed by the caller.
        unsafe {
            if self.targets.as_ref().is_none_or(|t| t.key != key) {
                self.targets = None;
                self.targets = Some(self.new_targets(key, &stripes)?);
            }
            let targets = self.targets.as_ref().context("no targets")?;
            let (soft, origin) = (
                look.scanlines == Scanlines::Soft,
                Value::Vec2(scene.origin_x as f32, 0.0),
            );
            let mut picture = scene.rgb;
            if let (Some(composite), Some(signal)) = (&self.composite, &targets.signal) {
                signal.draw(composite, scene.rgb, self.phase_per_scanline);
                picture = signal.picture.image;
            }
            let output = scene.picture;
            match (&self.tube, &targets.tube) {
                (Tube::Reference(pass), TubeTargets::Reference(targets)) => {
                    let diffusion = targets.diffuse(pass, picture);
                    pass.crt.draw(
                        output,
                        picture.size,
                        &[
                            ("Picture", picture),
                            ("Mask", targets.tile.image),
                            ("Diffusion", diffusion),
                        ],
                        &[
                            ("PictureOrigin", origin),
                            (
                                "scanlineStrength",
                                Value::Float(pick(soft, SCANLINE_STRENGTH)),
                            ),
                            (
                                "maskStrength",
                                Value::Float(if stripes.width == 0 {
                                    0.0
                                } else {
                                    MASK_STRENGTH
                                }),
                            ),
                        ],
                    );
                }
                (Tube::Fast(pass), TubeTargets::Fast(targets)) => {
                    let original = picture.size;
                    pass.linearize
                        .draw(&targets.linear, original, &[("Source", picture)], &[]);
                    pass.filter.draw(
                        &targets.filtered,
                        original,
                        &[("Source", targets.linear.image)],
                        &[],
                    );
                    pass.bloom_horizontal.draw(
                        &targets.bloom_horizontal,
                        original,
                        &[("Source", targets.linear.image)],
                        &[],
                    );
                    pass.bloom_vertical.draw(
                        &targets.bloom,
                        original,
                        &[("Source", targets.bloom_horizontal.image)],
                        &[],
                    );
                    let shape = pick(soft, BEAM_SHAPES);
                    pass.scanlines.draw(
                        &targets.scanlines,
                        original,
                        &[("Source", targets.filtered.image)],
                        &[("scanlineShape", Value::Vec2(shape.0, shape.1))],
                    );
                    pass.mask.draw(
                        output,
                        original,
                        &[
                            ("Source", targets.scanlines.image),
                            ("BloomPass", targets.bloom.image),
                        ],
                        &[
                            ("PictureOrigin", origin),
                            ("masksize", Value::Float(stripes.width as f32)),
                            (
                                "mask_layout",
                                Value::Float(f32::from(u8::from(stripes.bgr))),
                            ),
                        ],
                    );
                }
                (Tube::Lightest(pass), TubeTargets::Lightest) => {
                    pass.draw(
                        output,
                        picture.size,
                        &[("Source", picture)],
                        &[
                            ("PictureOrigin", origin),
                            ("mask_stripe", Value::Float(stripes.width as f32)),
                            ("mask_bgr", Value::Float(f32::from(u8::from(stripes.bgr)))),
                            (
                                "scanline_thinness",
                                Value::Float(pick(soft, SCANLINE_THINNESS)),
                            ),
                        ],
                    );
                }
                _ => anyhow::bail!("the targets are not those of the tube"),
            }
        }
        Ok(())
    }

    /// # Safety
    /// The context is current.
    unsafe fn new_targets(&self, key: Key, stripes: &Stripes) -> anyhow::Result<Targets> {
        let gl = &self.gl;
        // SAFETY: guaranteed by the caller.
        unsafe {
            let signal = match &self.composite {
                Some(_) => Some(Signal::new(gl, key.rgb.1)?),
                None => None,
            };
            let tube = match &self.tube {
                Tube::Reference(pass) => TubeTargets::Reference(ReferenceTargets::new(
                    gl,
                    key.rgb,
                    key.picture,
                    stripes,
                    pass,
                )?),
                Tube::Fast(_) => TubeTargets::Fast(FastTargets::new(
                    gl,
                    (SIGNAL_WIDTH, key.rgb.1),
                    key.picture,
                )?),
                Tube::Lightest(_) => TubeTargets::Lightest,
            };
            Ok(Targets { key, signal, tube })
        }
    }
}
