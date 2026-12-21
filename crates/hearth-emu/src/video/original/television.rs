//! The television: composite video, then a tube whose look depends on the
//! level (ADR 0024).
#![allow(unsafe_code)]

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
/// Oversampling of the mask's stripes before they are brought to pixels.
const MASK_OVERSAMPLING: u32 = 16;
/// How much of the picture the mask darkens, in cathode-retro's own terms.
const MASK_STRENGTH: f32 = 0.4;
/// How many times the picture is halved along each axis to make the glow.
const REDUCTION_STEPS: u32 = 2;
/// The bloom of the fast tube has a fixed size, as in crt-guest-advanced.
const BLOOM_SIZE: (u32, u32) = (640, 480);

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
    unsafe fn new(gl: &glow::Context) -> anyhow::Result<Composite> {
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

    /// # Safety
    /// The context is current.
    unsafe fn delete(self, gl: &glow::Context) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            for pass in [
                self.encode,
                self.separate,
                self.modulate,
                self.decode,
                self.filter,
            ] {
                pass.delete(gl);
            }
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
    unsafe fn new(gl: &glow::Context, scanlines: u32) -> anyhow::Result<Signal> {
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
    unsafe fn draw(
        &self,
        gl: &glow::Context,
        passes: &Composite,
        rgb: Image,
        phase_per_scanline: f32,
    ) {
        let cycle = Value::Float(SAMPLES_PER_CYCLE as f32);
        let phase = Value::Float(phase_per_scanline);
        let original = rgb.size;
        // SAFETY: guaranteed by the caller.
        unsafe {
            passes.encode.draw(
                gl,
                &self.composite,
                original,
                &[("Source", rgb)],
                &[("samplesPerCycle", cycle), ("phaseIncrement", phase)],
            );
            passes.separate.draw(
                gl,
                &self.svideo,
                original,
                &[("Source", self.composite.image)],
                &[("samplesPerCycle", cycle)],
            );
            passes.modulate.draw(
                gl,
                &self.chroma,
                original,
                &[("Source", self.svideo.image)],
                &[("samplesPerCycle", cycle), ("phaseIncrement", phase)],
            );
            passes.decode.draw(
                gl,
                &self.decoded,
                original,
                &[
                    ("Source", self.svideo.image),
                    ("ModulatedChroma", self.chroma.image),
                ],
                &[("samplesPerCycle", cycle)],
            );
            passes.filter.draw(
                gl,
                &self.picture,
                original,
                &[("Source", self.decoded.image)],
                &[],
            );
        }
    }

    /// # Safety
    /// The context is current.
    unsafe fn delete(self, gl: &glow::Context) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            for target in [
                self.composite,
                self.svideo,
                self.chroma,
                self.decoded,
                self.picture,
            ] {
                target.delete(gl);
            }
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
    /// The picture, halved along one axis after another, then blurred.
    reduced: Vec<Target>,
    blurred: [Target; 2],
    /// One period of the mask, many texels to a stripe.
    mask: Target,
    /// One period of the mask at the size of the output's pixels.
    tile: Target,
}

impl Reference {
    /// # Safety
    /// The context is current.
    unsafe fn new(gl: &glow::Context) -> anyhow::Result<Reference> {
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
        gl: &glow::Context,
        rgb: (u32, u32),
        stripes: &Stripes,
        pass: &Reference,
    ) -> anyhow::Result<ReferenceTargets> {
        let new = |size, filter, wrap| {
            // SAFETY: guaranteed by the caller.
            unsafe { Target::new(gl, size, Format::Rgba8, filter, wrap) }
        };
        let mut reduced = Vec::new();
        let mut size = rgb;
        for _ in 0..REDUCTION_STEPS {
            size.0 = size.0.div_ceil(2);
            reduced.push(new(size, Filter::Linear, Wrap::Clamp)?);
            size.1 = size.1.div_ceil(2);
            reduced.push(new(size, Filter::Linear, Wrap::Clamp)?);
        }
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
                .draw(gl, &targets.mask, targets.mask.image.size, &[], &[]);
            pass.tile.draw(
                gl,
                &targets.tile,
                targets.tile.image.size,
                &[("Mask", targets.mask.image)],
                &[("bgr", Value::Float(f32::from(u8::from(stripes.bgr))))],
            );
        }
        Ok(targets)
    }

    /// Draws the glow of `rgb`.
    ///
    /// # Safety
    /// The context is current and the vertex array is bound.
    unsafe fn diffuse(&self, gl: &glow::Context, pass: &Reference, rgb: Image) -> Image {
        let mut source = rgb;
        let mut horizontal = true;
        for target in &self.reduced {
            let direction = if horizontal { (1.0, 0.0) } else { (0.0, 1.0) };
            // SAFETY: guaranteed by the caller.
            unsafe {
                pass.reduce.draw(
                    gl,
                    target,
                    rgb.size,
                    &[("Source", source)],
                    &[("direction", Value::Vec2(direction.0, direction.1))],
                );
            }
            source = target.image;
            horizontal = !horizontal;
        }
        for (target, direction) in self.blurred.iter().zip([(1.0, 0.0), (0.0, 1.0)]) {
            // SAFETY: guaranteed by the caller.
            unsafe {
                pass.blur.draw(
                    gl,
                    target,
                    rgb.size,
                    &[("Source", source)],
                    &[("direction", Value::Vec2(direction.0, direction.1))],
                );
            }
            source = target.image;
        }
        source
    }

    /// # Safety
    /// The context is current.
    unsafe fn delete(self, gl: &glow::Context) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            for target in self
                .reduced
                .into_iter()
                .chain(self.blurred)
                .chain([self.mask, self.tile])
            {
                target.delete(gl);
            }
        }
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
    unsafe fn new(gl: &glow::Context) -> anyhow::Result<Fast> {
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
        gl: &glow::Context,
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

    /// # Safety
    /// The context is current.
    unsafe fn delete(self, gl: &glow::Context) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            for target in [
                self.linear,
                self.filtered,
                self.bloom_horizontal,
                self.bloom,
                self.scanlines,
            ] {
                target.delete(gl);
            }
        }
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
    composite: Option<Composite>,
    tube: Tube,
    phase_per_scanline: f32,
    targets: Option<Targets>,
}

impl Television {
    /// # Safety
    /// The context is current.
    pub unsafe fn new(
        gl: &glow::Context,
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
    pub unsafe fn draw(
        &mut self,
        gl: &glow::Context,
        scene: &Scene<'_>,
        look: &Look,
    ) -> anyhow::Result<()> {
        let stripes = Stripes::of(look.mask);
        let key = Key {
            rgb: scene.rgb.size,
            picture: scene.picture.image.size,
            stripes: (stripes.width, stripes.bgr),
        };
        // SAFETY: guaranteed by the caller.
        unsafe {
            if self.targets.as_ref().is_none_or(|t| t.key != key) {
                if let Some(old) = self.targets.take() {
                    old.delete(gl);
                }
                self.targets = Some(self.new_targets(gl, key, &stripes)?);
            }
            let targets = self.targets.as_ref().context("no targets")?;
            let (soft, origin) = (
                look.scanlines == Scanlines::Soft,
                Value::Vec2(scene.origin_x as f32, 0.0),
            );
            let mut picture = scene.rgb;
            if let (Some(composite), Some(signal)) = (&self.composite, &targets.signal) {
                signal.draw(gl, composite, scene.rgb, self.phase_per_scanline);
                picture = signal.picture.image;
            }
            let output = scene.picture;
            match (&self.tube, &targets.tube) {
                (Tube::Reference(pass), TubeTargets::Reference(targets)) => {
                    let diffusion = targets.diffuse(gl, pass, scene.rgb);
                    pass.crt.draw(
                        gl,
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
                                Value::Float(if soft { 0.25 } else { 0.4 }),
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
                        .draw(gl, &targets.linear, original, &[("Source", picture)], &[]);
                    pass.filter.draw(
                        gl,
                        &targets.filtered,
                        original,
                        &[("Source", targets.linear.image)],
                        &[],
                    );
                    pass.bloom_horizontal.draw(
                        gl,
                        &targets.bloom_horizontal,
                        original,
                        &[("Source", targets.linear.image)],
                        &[],
                    );
                    pass.bloom_vertical.draw(
                        gl,
                        &targets.bloom,
                        original,
                        &[("Source", targets.bloom_horizontal.image)],
                        &[],
                    );
                    let shape = if soft { (3.5, 5.0) } else { (6.0, 8.0) };
                    pass.scanlines.draw(
                        gl,
                        &targets.scanlines,
                        original,
                        &[("Source", targets.filtered.image)],
                        &[("scanlineShape", Value::Vec2(shape.0, shape.1))],
                    );
                    pass.mask.draw(
                        gl,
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
                        gl,
                        output,
                        picture.size,
                        &[("Source", picture)],
                        &[
                            ("PictureOrigin", origin),
                            ("mask_stripe", Value::Float(stripes.width as f32)),
                            ("mask_bgr", Value::Float(f32::from(u8::from(stripes.bgr)))),
                            (
                                "scanline_thinness",
                                Value::Float(if soft { 0.75 } else { 1.0 }),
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
    unsafe fn new_targets(
        &self,
        gl: &glow::Context,
        key: Key,
        stripes: &Stripes,
    ) -> anyhow::Result<Targets> {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let signal = match &self.composite {
                Some(_) => Some(Signal::new(gl, key.rgb.1)?),
                None => None,
            };
            let tube = match &self.tube {
                Tube::Reference(pass) => {
                    TubeTargets::Reference(ReferenceTargets::new(gl, key.rgb, stripes, pass)?)
                }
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

    /// # Safety
    /// The context is current.
    pub unsafe fn delete(self, gl: &glow::Context) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            if let Some(targets) = self.targets {
                targets.delete(gl);
            }
            if let Some(composite) = self.composite {
                composite.delete(gl);
            }
            match self.tube {
                Tube::Reference(pass) => {
                    for p in [pass.reduce, pass.blur, pass.masks, pass.tile, pass.crt] {
                        p.delete(gl);
                    }
                }
                Tube::Fast(pass) => {
                    for p in [
                        pass.linearize,
                        pass.filter,
                        pass.bloom_horizontal,
                        pass.bloom_vertical,
                        pass.scanlines,
                        pass.mask,
                    ] {
                        p.delete(gl);
                    }
                }
                Tube::Lightest(pass) => pass.delete(gl),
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
            if let Some(signal) = self.signal {
                signal.delete(gl);
            }
            match self.tube {
                TubeTargets::Reference(targets) => targets.delete(gl),
                TubeTargets::Fast(targets) => targets.delete(gl),
                TubeTargets::Lightest => {}
            }
        }
    }
}
