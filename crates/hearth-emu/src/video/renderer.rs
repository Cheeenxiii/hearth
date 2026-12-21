//! Draws core frames with OpenGL ES 3.
//!
//! A frame goes from the core's buffer straight into a texture; the GPU
//! converts its pixel format and scales it. Sharp-bilinear filtering keeps
//! each source pixel a solid block and blends only the one-screen-pixel seam
//! between blocks, so the picture is crisp at any size without uneven pixels;
//! soft filtering is plain bilinear. Around the picture the screen is black,
//! or filled by [`Fill`] with the frame itself.
#![allow(unsafe_code)]

use anyhow::{Context as _, bail};
use glow::HasContext as _;

use super::fill::Fill;
use crate::libretro::{Frame, PixelFormat};
use crate::video::layout::{self, Rect};
use crate::video::{Picture, PictureSettings, Surround};

const VERTEX_SHADER: &str = r"#version 300 es
uniform vec2 crop;
out vec2 uv;
void main() {
    // One triangle covering the viewport; uv is 0..1 over the picture,
    // top row first as the core stores it, of which the centred `crop`
    // fraction shows.
    vec2 corner = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    uv = (vec2(corner.x, 1.0 - corner.y) - 0.5) * crop + 0.5;
    gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}
";

const PRECISION: &str = "precision highp float;\nprecision highp int;\n";

const FRAGMENT_SHADER: &str = r"
uniform vec2 size;
uniform vec2 prescale;
in vec2 uv;
out vec4 color;

vec3 at(ivec2 p) {
    return texel(clamp(p, ivec2(0), ivec2(size) - 1));
}

void main() {
    vec2 position = uv * size;
    vec2 centre = fract(position) - 0.5;
    vec2 edge = 0.5 - 0.5 / prescale;
    vec2 sharp = floor(position) + (centre - clamp(centre, -edge, edge)) * prescale + 0.5;
    vec2 p = sharp - 0.5;
    ivec2 i = ivec2(floor(p));
    vec2 w = p - floor(p);
    vec3 top = mix(at(i), at(i + ivec2(1, 0)), w.x);
    vec3 bottom = mix(at(i + ivec2(0, 1)), at(i + ivec2(1, 1)), w.x);
    color = vec4(mix(top, bottom, w.y), 1.0);
}
";

/// Decoding of one texel, per pixel format. 16-bit formats are uploaded as
/// integers because OpenGL ES has no filterable layout for `0RGB1555`.
fn texel_function(format: PixelFormat) -> &'static str {
    match format {
        PixelFormat::Xrgb8888 => {
            // Little-endian `XRGB8888` reaches the texture as B, G, R, X.
            r"uniform sampler2D frame;
vec3 texel(ivec2 p) { return texelFetch(frame, p, 0).bgr; }"
        }
        PixelFormat::Rgb565 => {
            r"uniform highp usampler2D frame;
vec3 texel(ivec2 p) {
    uint v = texelFetch(frame, p, 0).r;
    return vec3(float(v >> 11u), float((v >> 5u) & 63u), float(v & 31u)) / vec3(31.0, 63.0, 31.0);
}"
        }
        PixelFormat::Xrgb1555 => {
            r"uniform highp usampler2D frame;
vec3 texel(ivec2 p) {
    uint v = texelFetch(frame, p, 0).r;
    return vec3(float((v >> 10u) & 31u), float((v >> 5u) & 31u), float(v & 31u)) / 31.0;
}"
        }
    }
}

struct Texture {
    texture: glow::Texture,
    width: u32,
    height: u32,
}

/// The program that draws the frame, and where its parameters are.
#[derive(Clone, Copy)]
struct Scene {
    program: glow::Program,
    size: Option<glow::UniformLocation>,
    prescale: Option<glow::UniformLocation>,
    crop: Option<glow::UniformLocation>,
}

/// The prescale that turns sharp-bilinear into plain bilinear.
const SOFT: (f32, f32) = (1.0, 1.0);

impl Scene {
    /// Draws the texture of a frame of `size` pixels over the viewport,
    /// showing the centred `crop` fraction of it.
    ///
    /// # Safety
    /// The context is current, and `texture` and the bound vertex array are
    /// its own.
    unsafe fn draw(
        self,
        gl: &glow::Context,
        texture: glow::Texture,
        size: (u32, u32),
        prescale: (f32, f32),
        crop: (f32, f32),
    ) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            gl.use_program(Some(self.program));
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.uniform_2_f32(self.size.as_ref(), size.0 as f32, size.1 as f32);
            gl.uniform_2_f32(self.prescale.as_ref(), prescale.0, prescale.1);
            gl.uniform_2_f32(self.crop.as_ref(), crop.0, crop.1);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
    }
}

pub struct Renderer {
    format: PixelFormat,
    scene: Scene,
    vertex_array: glow::VertexArray,
    fill: Fill,
    texture: Option<Texture>,
    /// Size of the last frame uploaded, in pixels.
    frame: Option<(u32, u32)>,
}

impl Renderer {
    pub fn new(gl: &glow::Context, format: PixelFormat) -> anyhow::Result<Renderer> {
        let fragment = format!(
            "#version 300 es\n{PRECISION}{}\n{FRAGMENT_SHADER}",
            texel_function(format)
        );
        // SAFETY: the context is current on this thread (`Gpu`), and every
        // object created here belongs to it.
        unsafe {
            let program = link(gl, VERTEX_SHADER, &fragment)?;
            let vertex_array = gl
                .create_vertex_array()
                .map_err(anyhow::Error::msg)
                .context("no vertex array")?;
            gl.use_program(Some(program));
            let frame = gl.get_uniform_location(program, "frame");
            gl.uniform_1_i32(frame.as_ref(), 0);
            Ok(Renderer {
                format,
                scene: Scene {
                    program,
                    size: gl.get_uniform_location(program, "size"),
                    prescale: gl.get_uniform_location(program, "prescale"),
                    crop: gl.get_uniform_location(program, "crop"),
                },
                vertex_array,
                fill: Fill::new(gl)?,
                texture: None,
                frame: None,
            })
        }
    }

    /// Copies `frame` from the core's memory into the texture.
    pub fn upload(&mut self, gl: &glow::Context, frame: &Frame<'_>) -> anyhow::Result<()> {
        if frame.format != self.format {
            bail!("the core changed its pixel format after loading");
        }
        let bytes = self.format.bytes_per_pixel();
        if !frame.pitch.is_multiple_of(bytes) {
            bail!(
                "the frame pitch {} is not a whole number of pixels",
                frame.pitch
            );
        }
        let row_length = i32::try_from(frame.pitch / bytes).context("frame pitch")?;
        let (width, height) = (
            i32::try_from(frame.width).context("frame width")?,
            i32::try_from(frame.height).context("frame height")?,
        );
        let (internal, layout, kind) = match self.format {
            PixelFormat::Xrgb8888 => (glow::RGBA8, glow::RGBA, glow::UNSIGNED_BYTE),
            PixelFormat::Rgb565 | PixelFormat::Xrgb1555 => {
                (glow::R16UI, glow::RED_INTEGER, glow::UNSIGNED_SHORT)
            }
        };
        // SAFETY: the context is current; `frame.pixels` covers `height`
        // rows of `row_length` pixels (checked by the libretro layer), which
        // is exactly what the unpack state below makes GL read.
        unsafe {
            let texture = match &self.texture {
                Some(t) if t.width >= frame.width && t.height >= frame.height => t.texture,
                _ => self.allocate(gl, internal, frame.width, frame.height)?,
            };
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, row_length);
            gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                0,
                width,
                height,
                layout,
                kind,
                glow::PixelUnpackData::Slice(Some(frame.pixels)),
            );
        }
        self.frame = Some((frame.width, frame.height));
        Ok(())
    }

    /// Draws the last uploaded frame in `picture`, on a `screen` of pixels
    /// that is black or filled as `settings` say.
    pub fn draw(
        &mut self,
        gl: &glow::Context,
        screen: (u32, u32),
        picture: Rect,
        settings: PictureSettings,
    ) -> anyhow::Result<()> {
        // SAFETY: the context is current and the objects are its own.
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.viewport(0, 0, saturate(screen.0), saturate(screen.1));
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            let (Some(texture), Some(size)) = (&self.texture, self.frame) else {
                return Ok(());
            };
            if picture.width == 0 || picture.height == 0 {
                return Ok(());
            }
            let (texture, scene) = (texture.texture, self.scene);
            gl.bind_vertex_array(Some(self.vertex_array));
            gl.active_texture(glow::TEXTURE0);
            if settings.surround == Surround::Blurred
                && (picture.width < screen.0 || picture.height < screen.1)
            {
                let crop = layout::cover(screen, picture);
                self.fill.draw(gl, screen, || {
                    scene.draw(gl, texture, size, SOFT, crop);
                })?;
            }
            // GL counts rows from the bottom of the surface.
            let bottom = screen.1.saturating_sub(picture.y + picture.height);
            gl.viewport(
                saturate(picture.x),
                saturate(bottom),
                saturate(picture.width),
                saturate(picture.height),
            );
            let prescale = match settings.picture {
                Picture::Sharp => (
                    (picture.width / size.0).max(1) as f32,
                    (picture.height / size.1).max(1) as f32,
                ),
                Picture::Soft | Picture::Original => SOFT,
            };
            scene.draw(gl, texture, size, prescale, (1.0, 1.0));
        }
        Ok(())
    }

    /// # Safety
    /// The context is current.
    unsafe fn allocate(
        &mut self,
        gl: &glow::Context,
        internal: u32,
        width: u32,
        height: u32,
    ) -> anyhow::Result<glow::Texture> {
        // SAFETY: guaranteed by the caller.
        unsafe {
            if let Some(old) = self.texture.take() {
                gl.delete_texture(old.texture);
            }
            let texture = gl
                .create_texture()
                .map_err(anyhow::Error::msg)
                .context("no texture")?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            // Filtering happens in the shader; texelFetch needs no sampler.
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::NEAREST as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::NEAREST as i32,
            );
            gl.tex_storage_2d(
                glow::TEXTURE_2D,
                1,
                internal,
                saturate(width),
                saturate(height),
            );
            self.texture = Some(Texture {
                texture,
                width,
                height,
            });
            Ok(texture)
        }
    }
}

pub(super) fn saturate(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// # Safety
/// The context is current.
pub(super) unsafe fn link(
    gl: &glow::Context,
    vertex: &str,
    fragment: &str,
) -> anyhow::Result<glow::Program> {
    // SAFETY: guaranteed by the caller.
    unsafe {
        let program = gl.create_program().map_err(anyhow::Error::msg)?;
        let mut shaders = Vec::new();
        for (kind, source) in [
            (glow::VERTEX_SHADER, vertex),
            (glow::FRAGMENT_SHADER, fragment),
        ] {
            let shader = gl.create_shader(kind).map_err(anyhow::Error::msg)?;
            gl.shader_source(shader, source);
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                bail!(
                    "shader compilation failed: {}",
                    gl.get_shader_info_log(shader)
                );
            }
            gl.attach_shader(program, shader);
            shaders.push(shader);
        }
        gl.link_program(program);
        for shader in shaders {
            gl.detach_shader(program, shader);
            gl.delete_shader(shader);
        }
        if !gl.get_program_link_status(program) {
            bail!(
                "shader linking failed: {}",
                gl.get_program_info_log(program)
            );
        }
        Ok(program)
    }
}
