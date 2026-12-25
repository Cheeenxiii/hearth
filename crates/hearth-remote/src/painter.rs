//! Draws the pictures of the stream, in the colours that the engine asks the computer for:
//! BT.709 in the narrow range, with half of the colour samples each way.
//!
//! What a GPU decoded is drawn from the decoder's own buffers.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::os::fd::AsRawFd as _;

use anyhow::{Context as _, bail, ensure};
use glow::HasContext as _;
use hearth_decoder::{GpuLayer, MemoryPlane, Picture, Planes};
use khronos_egl as egl;

const VERTEX_SHADER: &str = r"#version 300 es
out vec2 at;

void main() {
    // A triangle that covers the viewport; `at` goes down, as the lines of a picture.
    vec2 corner = vec2(gl_VertexID == 1 ? 3.0 : -1.0, gl_VertexID == 2 ? 3.0 : -1.0);
    at = vec2(corner.x + 1.0, 1.0 - corner.y) / 2.0;
    gl_Position = vec4(corner, 0.0, 1.0);
}
";

/// `CHROMA(at)` is the two samples of the colour, which are in one texture or in two.
const FRAGMENT_SHADER: &str = r"
precision highp float;
uniform sampler2D plane0;
uniform sampler2D plane1;
uniform sampler2D plane2;
in vec2 at;
out vec4 color;

void main() {
    // A sample of the colour is at the left one of the two pixels that it is for.
    vec2 side = 0.25 / vec2(textureSize(plane1, 0));
    float y = (255.0 * texture(plane0, at).r - 16.0) / 219.0;
    vec2 c = (255.0 * CHROMA(vec2(at.x + side.x, at.y)) - 128.0) / 224.0;
    color = vec4(
        y + 1.5748 * c.y,
        y - 0.1873 * c.x - 0.4681 * c.y,
        y + 1.8556 * c.x,
        1.0);
}
";
const CHROMA_TOGETHER: &str = "#define CHROMA(at) texture(plane1, at).rg\n";
const CHROMA_APART: &str =
    "#define CHROMA(at) vec2(texture(plane1, at).r, texture(plane2, at).r)\n";

/// `EGL_EXT_image_dma_buf_import`, and its modifiers.
const LINUX_DMA_BUF: egl::Enum = 0x3270;
const LINUX_DRM_FOURCC: egl::Attrib = 0x3271;
/// For each plane of memory: its file, offset, pitch, and the halves of its modifier.
const DMA_BUF_PLANES: [[egl::Attrib; 5]; 4] = [
    [0x3272, 0x3273, 0x3274, 0x3443, 0x3444],
    [0x3275, 0x3276, 0x3277, 0x3445, 0x3446],
    [0x3278, 0x3279, 0x327A, 0x3447, 0x3448],
    [0x3440, 0x3441, 0x3442, 0x3449, 0x344A],
];
/// `DRM_FORMAT_R8`: one sample.
const R8: u32 = 0x2020_3852;
/// `DRM_FORMAT_GR88`: U, then V.
const GR88: u32 = 0x3838_5247;
/// `DRM_FORMAT_MOD_LINEAR`: line after line.
const LINEAR: u64 = 0;
/// `DRM_FORMAT_MOD_INVALID`: the driver knows the layout by itself.
const NO_MODIFIER: u64 = 0x00ff_ffff_ffff_ffff;

type Egl = egl::Instance<egl::Static>;
/// `glEGLImageTargetTexture2DOES`.
type ImageToTexture = unsafe extern "system" fn(u32, *mut c_void);

/// Draws one picture at a time, with an OpenGL ES context that nothing else draws with.
pub struct Painter {
    gl: glow::Context,
    egl: Egl,
    display: egl::Display,
    /// Where the driver draws from buffers.
    image_to_texture: Option<ImageToTexture>,
    /// Whether it takes the modifiers of these buffers.
    modifiers: bool,
    together: glow::Program,
    apart: glow::Program,
    vertices: glow::VertexArray,
    shown: Option<Shown>,
}

/// The picture that is drawn.
struct Shown {
    size: (u32, u32),
    textures: Vec<glow::Texture>,
    /// For what a GPU decoded: keeps the decoder from writing in the buffers that the
    /// textures are of.
    on_gpu: Option<Picture>,
}

impl Painter {
    /// # Safety
    /// An OpenGL ES 3 context of `display`, whose functions are `gl`, is current now and
    /// whenever the value is used or dropped. Its state is what a new one has, but for what
    /// the painter changes.
    pub unsafe fn new(gl: glow::Context, display: egl::Display) -> anyhow::Result<Self> {
        let egl = egl::Instance::new(egl::Static);
        let extensions = egl
            .query_string(Some(display), egl::EXTENSIONS)
            .context("cannot read the extensions of EGL")?
            .to_string_lossy();
        let has = |name| extensions.split(' ').any(|extension| extension == name);
        let image_to_texture = egl
            .get_proc_address("glEGLImageTargetTexture2DOES")
            .filter(|_| {
                has("EGL_EXT_image_dma_buf_import")
                    && gl.supported_extensions().contains("GL_OES_EGL_image")
            })
            // SAFETY: the function has this type in `GL_OES_EGL_image`.
            .map(|function| unsafe {
                std::mem::transmute::<extern "system" fn(), ImageToTexture>(function)
            });
        let modifiers = has("EGL_EXT_image_dma_buf_import_modifiers");
        // SAFETY: the context is current. What is made is deleted with it if a step fails,
        // which the engine does not survive.
        unsafe {
            Ok(Self {
                together: program(&gl, CHROMA_TOGETHER)?,
                apart: program(&gl, CHROMA_APART)?,
                vertices: gl.create_vertex_array().map_err(anyhow::Error::msg)?,
                gl,
                egl,
                display,
                image_to_texture,
                modifiers,
                shown: None,
            })
        }
    }

    /// Takes the picture to draw from now on.
    pub fn show(&mut self, picture: Picture) -> anyhow::Result<()> {
        let size = picture.size();
        match picture.planes()? {
            Planes::Memory(planes) => self.show_memory(size, &planes),
            Planes::Gpu(layers) => {
                let textures = self.import(size, &layers)?;
                drop(layers);
                self.replace(Some(Shown {
                    size,
                    textures,
                    on_gpu: Some(picture),
                }));
                Ok(())
            }
        }
    }

    fn show_memory(&mut self, size: (u32, u32), planes: &[MemoryPlane<'_>]) -> anyhow::Result<()> {
        for (index, plane) in planes.iter().enumerate() {
            let (width, height) = plane_size(size, index);
            let length = plane.pitch * height.saturating_sub(1) as usize + width as usize;
            ensure!(
                plane.pitch >= width as usize && plane.samples.len() >= length,
                "a plane is too short"
            );
        }
        if self
            .shown
            .as_ref()
            .is_none_or(|shown| shown.size != size || shown.on_gpu.is_some())
        {
            let mut textures = Vec::new();
            for plane in 0..planes.len() {
                match self.texture(Some(plane_size(size, plane))) {
                    Ok(texture) => textures.push(texture),
                    Err(error) => {
                        self.delete(&textures);
                        return Err(error);
                    }
                }
            }
            self.replace(Some(Shown {
                size,
                textures,
                on_gpu: None,
            }));
        }
        let textures = self.shown.iter().flat_map(|shown| &shown.textures);
        for (index, (plane, &texture)) in planes.iter().zip(textures).enumerate() {
            let (width, height) = plane_size(size, index);
            // SAFETY: the context is current, with no other way of reading samples than the two
            // that are set here. The texture has this size, and the samples are as many as are
            // read, by the check above.
            unsafe {
                self.gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                self.gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
                self.gl
                    .pixel_store_i32(glow::UNPACK_ROW_LENGTH, plane.pitch.try_into()?);
                self.gl.tex_sub_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    0,
                    0,
                    width.try_into()?,
                    height.try_into()?,
                    glow::RED,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(plane.samples)),
                );
            }
        }
        self.check("take the picture")
    }

    /// Makes textures of a decoder's buffers. Unverified with those of a GPU.
    fn import(
        &self,
        size: (u32, u32),
        layers: &[GpuLayer<'_>],
    ) -> anyhow::Result<Vec<glow::Texture>> {
        let formats: Vec<u32> = layers.iter().map(|layer| layer.format).collect();
        ensure!(
            matches!(formats[..], [R8, GR88] | [R8, R8, R8]),
            "a picture in the unknown formats {formats:#x?}"
        );
        let image_to_texture = self
            .image_to_texture
            .context("the driver draws nothing from a buffer")?;
        let mut textures = Vec::new();
        for (index, layer) in layers.iter().enumerate() {
            let imported = self
                .image(plane_size(size, index), layer)
                .and_then(|image| {
                    let texture = self.texture(None);
                    if let Ok(texture) = texture {
                        textures.push(texture);
                        // SAFETY: the context is current, and the texture that is bound has no
                        // storage of its own.
                        unsafe { image_to_texture(glow::TEXTURE_2D, image.as_ptr()) };
                    }
                    // The texture keeps the buffer.
                    let destroyed = self.egl.destroy_image(self.display, image);
                    texture?;
                    destroyed.context("cannot let go of an image")?;
                    self.check("draw from the decoder's buffer")
                });
            if let Err(error) = imported {
                self.delete(&textures);
                return Err(error);
            }
        }
        Ok(textures)
    }

    fn image(&self, size: (u32, u32), layer: &GpuLayer<'_>) -> anyhow::Result<egl::Image> {
        let mut attributes = vec![
            egl::WIDTH as egl::Attrib,
            size.0 as egl::Attrib,
            egl::HEIGHT as egl::Attrib,
            size.1 as egl::Attrib,
            LINUX_DRM_FOURCC,
            layer.format as egl::Attrib,
        ];
        for (plane, [file, offset, pitch, low, high]) in layer.planes.iter().zip(DMA_BUF_PLANES) {
            attributes.extend([
                file,
                plane.buffer.as_raw_fd() as egl::Attrib,
                offset,
                plane.offset as egl::Attrib,
                pitch,
                plane.pitch as egl::Attrib,
            ]);
            if self.modifiers && plane.modifier != NO_MODIFIER {
                attributes.extend([
                    low,
                    (plane.modifier & 0xffff_ffff) as egl::Attrib,
                    high,
                    (plane.modifier >> 32) as egl::Attrib,
                ]);
            }
        }
        ensure!(
            self.modifiers
                || layer
                    .planes
                    .iter()
                    .all(|plane| matches!(plane.modifier, LINEAR | NO_MODIFIER)),
            "the driver cannot be told the layout of the decoder's buffer"
        );
        attributes.push(egl::ATTRIB_NONE);
        // SAFETY: an image of a buffer is made without a context nor a client buffer.
        unsafe {
            self.egl.create_image(
                self.display,
                egl::Context::from_ptr(egl::NO_CONTEXT),
                LINUX_DMA_BUF,
                egl::ClientBuffer::from_ptr(std::ptr::null_mut()),
                &attributes,
            )
        }
        .context("the driver cannot draw from the decoder's buffer")
    }

    /// Fails with the last error of OpenGL, if there is one.
    fn check(&self, what: &str) -> anyhow::Result<()> {
        // SAFETY: the context is current.
        match unsafe { self.gl.get_error() } {
            glow::NO_ERROR => Ok(()),
            error => bail!("cannot {what}: OpenGL error {error:#x}"),
        }
    }

    /// Makes a texture and binds it, with room for one sample a pixel if it has a `size`.
    fn texture(&self, size: Option<(u32, u32)>) -> anyhow::Result<glow::Texture> {
        let gl = &self.gl;
        // SAFETY: the context is current.
        unsafe {
            let texture = gl.create_texture().map_err(anyhow::Error::msg)?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            for (parameter, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, parameter, value.cast_signed());
            }
            if let Some((width, height)) = size {
                gl.tex_storage_2d(
                    glow::TEXTURE_2D,
                    1,
                    glow::R8,
                    width.try_into()?,
                    height.try_into()?,
                );
            }
            if let Err(error) = self.check("make a texture") {
                gl.delete_texture(texture);
                return Err(error);
            }
            Ok(texture)
        }
    }

    /// Draws the last picture as large as a window of `window` pixels takes, in the middle of
    /// black. It is all black before the first one.
    pub fn draw(&self, window: (u32, u32)) -> anyhow::Result<()> {
        let gl = &self.gl;
        // SAFETY: the context is current, and the objects are of it.
        unsafe {
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            let Some(shown) = &self.shown else {
                return Ok(());
            };
            let [x, y, width, height] = fit(shown.size, window);
            gl.viewport(
                x.try_into()?,
                y.try_into()?,
                width.try_into()?,
                height.try_into()?,
            );
            let program = if shown.textures.len() == 2 {
                self.together
            } else {
                self.apart
            };
            gl.use_program(Some(program));
            gl.bind_vertex_array(Some(self.vertices));
            for (unit, &texture) in (0..).zip(&shown.textures) {
                gl.active_texture(glow::TEXTURE0 + unit);
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            }
            gl.active_texture(glow::TEXTURE0);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
        self.check("draw the picture")
    }

    fn replace(&mut self, shown: Option<Shown>) {
        if let Some(before) = std::mem::replace(&mut self.shown, shown) {
            self.delete(&before.textures);
        }
    }

    fn delete(&self, textures: &[glow::Texture]) {
        for &texture in textures {
            // SAFETY: the context is current, and the texture is of it.
            unsafe { self.gl.delete_texture(texture) };
        }
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        self.replace(None);
        // SAFETY: the context is current, and the objects are of it.
        unsafe {
            self.gl.delete_program(self.together);
            self.gl.delete_program(self.apart);
            self.gl.delete_vertex_array(self.vertices);
        }
    }
}

/// The size of a plane: the first has a sample for each pixel, the others for each four.
fn plane_size((width, height): (u32, u32), plane: usize) -> (u32, u32) {
    if plane == 0 {
        (width, height)
    } else {
        (width.div_ceil(2), height.div_ceil(2))
    }
}

/// Where a picture goes in a window: x, y, width and height.
fn fit(picture: (u32, u32), window: (u32, u32)) -> [u32; 4] {
    let scaled = |to: u32, from: u32, by: u32| {
        let scaled = (u64::from(to) * u64::from(by) + u64::from(from) / 2) / u64::from(from.max(1));
        u32::try_from(scaled).unwrap_or(u32::MAX)
    };
    let (width, height) = window;
    let (width, height) =
        if u64::from(width) * u64::from(picture.1) <= u64::from(height) * u64::from(picture.0) {
            (width, scaled(width, picture.0, picture.1).min(height))
        } else {
            (scaled(height, picture.1, picture.0).min(width), height)
        };
    [
        (window.0 - width) / 2,
        (window.1 - height) / 2,
        width,
        height,
    ]
}

/// # Safety
/// The context is current.
unsafe fn program(gl: &glow::Context, chroma: &str) -> anyhow::Result<glow::Program> {
    let fragment = format!("#version 300 es\n{chroma}{FRAGMENT_SHADER}");
    // SAFETY: the caller's.
    unsafe {
        let program = gl.create_program().map_err(anyhow::Error::msg)?;
        for (kind, source) in [
            (glow::VERTEX_SHADER, VERTEX_SHADER),
            (glow::FRAGMENT_SHADER, &fragment),
        ] {
            let shader = gl.create_shader(kind).map_err(anyhow::Error::msg)?;
            gl.shader_source(shader, source);
            gl.compile_shader(shader);
            ensure!(
                gl.get_shader_compile_status(shader),
                "a shader does not compile: {}",
                gl.get_shader_info_log(shader)
            );
            gl.attach_shader(program, shader);
            gl.delete_shader(shader);
        }
        gl.link_program(program);
        ensure!(
            gl.get_program_link_status(program),
            "the shaders do not link: {}",
            gl.get_program_info_log(program)
        );
        gl.use_program(Some(program));
        for (unit, name) in (0..).zip(["plane0", "plane1", "plane2"]) {
            gl.uniform_1_i32(gl.get_uniform_location(program, name).as_ref(), unit);
        }
        Ok(program)
    }
}

#[cfg(test)]
mod tests;
