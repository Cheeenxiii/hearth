//! The rendering context of a core that draws with the GPU, and the copy of its frames.
//!
//! The core has an OpenGL ES context of its own that shares objects with the host's, so
//! neither disturbs the state of the other. It has no surface: the core draws into a
//! framebuffer whose colour is a texture, which the host reads. EGL shares objects only
//! between contexts of one API (EGL 1.5, 2.4), which is why the core must draw with
//! OpenGL ES like the host.
//!
//! The two contexts are current in turn on one thread, and their work is ordered on the
//! GPU by fences: the CPU waits for neither. OpenGL ES 3.2, chapter 5, asks a context
//! that reads what another wrote to wait for its completion, then to attach the object
//! again, which [`Copier::copy`] does.
#![allow(unsafe_code)]

use std::ffi::{CStr, c_void};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::Duration;

use anyhow::{Context as _, ensure};
use glow::HasContext as _;
use khronos_egl as egl;

use super::layout::Rect;
use super::timer::{self, Timer};
use crate::libretro::{HardwareContext, HardwareFrame};

type Instance = egl::Instance<egl::Static>;

/// Lets a context be current without a surface.
const SURFACELESS: &str = "EGL_KHR_surfaceless_context";

/// A context and the surfaces it draws to and reads from, as current on a thread.
#[derive(Clone, Copy)]
struct Current {
    display: egl::Display,
    draw: Option<egl::Surface>,
    read: Option<egl::Surface>,
    context: egl::Context,
}

impl Current {
    fn get(egl: &Instance) -> anyhow::Result<Current> {
        Ok(Current {
            display: egl.get_current_display().context("no EGL display")?,
            draw: egl.get_current_surface(egl::DRAW),
            read: egl.get_current_surface(egl::READ),
            context: egl.get_current_context().context("no EGL context")?,
        })
    }

    fn make(self, egl: &Instance) -> anyhow::Result<()> {
        egl.make_current(self.display, self.draw, self.read, Some(self.context))
            .context("cannot make an OpenGL ES context current")
    }
}

/// The context, framebuffer and texture a core draws with. Its owner drops it before the
/// host's EGL display.
pub struct CoreContext {
    egl: Instance,
    /// The functions of both contexts, which are of the same API and configuration.
    gl: glow::Context,
    core: Current,
    /// What was current when the core's context was entered.
    host: Current,
    framebuffer: glow::Framebuffer,
    texture: glow::Texture,
    size: (u32, u32),
    /// Times the frames, if that is asked for and the GPU can.
    timer: Option<Timer>,
}

impl CoreContext {
    /// Creates a context of OpenGL ES `version`, sharing objects with the host's, which is
    /// current, and a framebuffer of `size` pixels in it. The GPU times what is drawn in it
    /// if `timed`.
    pub fn new(version: (u32, u32), size: (u32, u32), timed: bool) -> anyhow::Result<CoreContext> {
        let egl = Instance::new(egl::Static);
        let host = Current::get(&egl)?;
        let extensions = egl
            .query_string(Some(host.display), egl::EXTENSIONS)
            .context("cannot read the EGL extensions")?;
        ensure!(
            extensions
                .to_string_lossy()
                .split(' ')
                .any(|extension| extension == SURFACELESS),
            "EGL lacks {SURFACELESS}"
        );
        let config = config_of(&egl, host)?;
        let (major, minor) = version;
        let context = egl
            .create_context(
                host.display,
                config,
                Some(host.context),
                &[
                    egl::CONTEXT_MAJOR_VERSION,
                    i32::try_from(major).context("major version")?,
                    egl::CONTEXT_MINOR_VERSION,
                    i32::try_from(minor).context("minor version")?,
                    egl::NONE,
                ],
            )
            .with_context(|| format!("no OpenGL ES {major}.{minor} context for the core"))?;
        let core = Current {
            display: host.display,
            draw: None,
            read: None,
            context,
        };
        let target = core.make(&egl).and_then(|()| {
            // SAFETY: the context just made current is one of OpenGL ES 3.
            let gl = unsafe { functions(&egl) };
            // SAFETY: the core's context is current.
            let target = unsafe { create_target(&gl, size) }?;
            let timer = (timed && timer::is_supported(&gl)).then(Timer::default);
            Ok((gl, target, timer))
        });
        let restored = host.make(&egl);
        match target.and_then(|target| restored.map(|()| target)) {
            Ok((gl, (framebuffer, texture), timer)) => Ok(CoreContext {
                egl,
                gl,
                core,
                host,
                framebuffer,
                texture,
                size,
                timer,
            }),
            Err(error) => {
                // The error reported is the first one.
                let _ = egl.destroy_context(host.display, context);
                Err(error)
            }
        }
    }

    /// Makes `next` current, its later commands ordered on the GPU after those given so
    /// far to the context that is current now. `next` is current even when there is no
    /// fence to order them with.
    fn switch(&self, next: Current) -> anyhow::Result<()> {
        // SAFETY: a context sharing objects with `next` is current, then `next` is. The
        // flush submits the fence, without which waiting for it could never end. A sync
        // object deleted while a wait for it is pending lives until the wait ends.
        unsafe {
            let fence = self.gl.fence_sync(glow::SYNC_GPU_COMMANDS_COMPLETE, 0);
            self.gl.flush();
            let switched = next.make(&self.egl);
            let fence = fence.map_err(anyhow::Error::msg).context("no fence");
            if let (Ok(()), Ok(fence)) = (&switched, &fence) {
                self.gl.wait_sync(*fence, 0, glow::TIMEOUT_IGNORED);
            }
            if let Ok(fence) = fence {
                self.gl.delete_sync(fence);
            }
            switched.and(fence.map(drop))
        }
    }
}

impl HardwareContext for CoreContext {
    fn enter(&mut self) -> anyhow::Result<()> {
        self.host = Current::get(&self.egl)?;
        self.switch(self.core)
            .or_else(|error| self.host.make(&self.egl).and(Err(error)))?;
        if let Some(timer) = &mut self.timer {
            // SAFETY: the core's context is current, and the timer is its own.
            unsafe { timer.begin(&self.gl) };
        }
        Ok(())
    }

    fn leave(&mut self) -> anyhow::Result<()> {
        if let Some(timer) = &mut self.timer {
            // SAFETY: the core's context is still current.
            unsafe { timer.end(&self.gl) };
        }
        self.switch(self.host)
    }

    fn framebuffer(&self) -> NonZeroU32 {
        self.framebuffer.0
    }

    fn texture(&self) -> NonZeroU32 {
        self.texture.0
    }

    fn size(&self) -> (u32, u32) {
        self.size
    }

    fn drawing_time(&mut self) -> Option<Duration> {
        self.timer.as_mut()?.take()
    }

    fn proc_address(&self, name: &CStr) -> *const c_void {
        name.to_str()
            .ok()
            .and_then(|name| self.egl.get_proc_address(name))
            .map_or(std::ptr::null(), |f| f as *const c_void)
    }
}

impl Drop for CoreContext {
    fn drop(&mut self) {
        // The framebuffer goes with its context; the texture is shared, and any context
        // that shares it can delete it.
        // SAFETY: a context that shares the texture is current: the host's, or the
        // core's own when EGL refused to leave it.
        unsafe { self.gl.delete_texture(self.texture) };
        if let Err(error) = self
            .egl
            .destroy_context(self.core.display, self.core.context)
        {
            tracing::warn!(%error, "cannot destroy the core's rendering context");
        }
    }
}

/// The OpenGL ES functions of the current context.
///
/// # Safety
/// An OpenGL ES 3 context is current, and is again whenever they are called.
pub unsafe fn functions(egl: &Instance) -> glow::Context {
    // SAFETY: guaranteed by the caller; the loader returns the context's functions.
    unsafe {
        glow::Context::from_loader_function(|name| {
            egl.get_proc_address(name)
                .map_or(std::ptr::null(), |f| f as *const c_void)
        })
    }
}

/// The configuration of the context `current`.
fn config_of(egl: &Instance, current: Current) -> anyhow::Result<egl::Config> {
    let id = egl
        .query_context(current.display, current.context, egl::CONFIG_ID)
        .context("cannot read the configuration of the host's context")?;
    egl.choose_first_config(current.display, &[egl::CONFIG_ID, id, egl::NONE])
        .context("cannot choose the configuration of the host's context")?
        .context("the host's context has no configuration")
}

/// Creates a framebuffer that draws into a new texture of `size` pixels, black.
///
/// # Safety
/// An OpenGL ES 3 context with `gl`'s functions is current.
unsafe fn create_target(
    gl: &glow::Context,
    size: (u32, u32),
) -> anyhow::Result<(glow::Framebuffer, glow::Texture)> {
    // SAFETY: guaranteed by the caller.
    unsafe {
        let texture = create_texture(gl, glow::RGBA8, size)?;
        let framebuffer = gl
            .create_framebuffer()
            .map_err(anyhow::Error::msg)
            .context("no framebuffer")?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            glow::TEXTURE_2D,
            Some(texture),
            0,
        );
        let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
        ensure!(
            status == glow::FRAMEBUFFER_COMPLETE,
            "the core's framebuffer is incomplete ({status:#x})"
        );
        gl.clear_color(0.0, 0.0, 0.0, 1.0);
        gl.clear(glow::COLOR_BUFFER_BIT);
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        Ok((framebuffer, texture))
    }
}

/// Creates a texture for a picture of `size` pixels of the format `internal`, to read
/// texel by texel: a core's framebuffer, or the host's copy of a frame.
///
/// # Safety
/// An OpenGL ES 3 context with `gl`'s functions is current.
pub unsafe fn create_texture(
    gl: &glow::Context,
    internal: u32,
    size: (u32, u32),
) -> anyhow::Result<glow::Texture> {
    let width = i32::try_from(size.0).context("texture width")?;
    let height = i32::try_from(size.1).context("texture height")?;
    // SAFETY: guaranteed by the caller.
    unsafe {
        let texture = gl
            .create_texture()
            .map_err(anyhow::Error::msg)
            .context("no texture")?;
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        for filter in [glow::TEXTURE_MIN_FILTER, glow::TEXTURE_MAG_FILTER] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, filter, glow::NEAREST as i32);
        }
        gl.tex_storage_2d(glow::TEXTURE_2D, 1, internal, width, height);
        gl.bind_texture(glow::TEXTURE_2D, None);
        Ok(texture)
    }
}

/// Copies frames of a core that draws with the GPU into the host's own textures.
pub struct Copier {
    gl: Rc<glow::Context>,
    source: glow::Framebuffer,
    destination: glow::Framebuffer,
}

impl Copier {
    /// Works in the host's context, which is current whenever a method is called.
    pub fn new(gl: &Rc<glow::Context>) -> anyhow::Result<Copier> {
        // SAFETY: the host's context is current.
        let create = || unsafe { gl.create_framebuffer() }.map_err(anyhow::Error::msg);
        Ok(Copier {
            gl: Rc::clone(gl),
            source: create().context("no framebuffer")?,
            destination: create().context("no framebuffer")?,
        })
    }

    /// Copies `region` of the picture `frame`, in pixels from its top-left corner, to the
    /// origin of `into`, an `RGBA8` texture of [`create_texture`], top row first.
    pub fn copy(
        &self,
        frame: &HardwareFrame,
        region: Rect,
        into: glow::Texture,
    ) -> anyhow::Result<()> {
        let (width, height) = frame.size;
        let within = |start: u32, length: u32, end: u32| {
            start.checked_add(length).is_some_and(|last| last <= end)
        };
        ensure!(
            within(region.x, region.width, width) && within(region.y, region.height, height),
            "{region:?} is not within the core's picture of {width}x{height}"
        );
        let edges = |start: u32, length: u32| -> anyhow::Result<(i32, i32)> {
            Ok((i32::try_from(start)?, i32::try_from(start + length)?))
        };
        let (left, right) = edges(region.x, region.width)?;
        let (mut top, mut bottom) = edges(region.y, region.height)?;
        if frame.bottom_left_origin {
            let height = i32::try_from(height)?;
            (top, bottom) = (height - top, height - bottom);
        }
        let gl = &self.gl;
        // SAFETY: the host's context is current, both framebuffers are its own, and the
        // frame's texture is shared with it.
        unsafe {
            for (target, framebuffer, texture) in [
                (
                    glow::READ_FRAMEBUFFER,
                    self.source,
                    glow::NativeTexture(frame.texture),
                ),
                (glow::DRAW_FRAMEBUFFER, self.destination, into),
            ] {
                gl.bind_framebuffer(target, Some(framebuffer));
                gl.framebuffer_texture_2d(
                    target,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(texture),
                    0,
                );
            }
            gl.blit_framebuffer(
                left,
                top,
                right,
                bottom,
                0,
                0,
                right - left,
                (bottom - top).abs(),
                glow::COLOR_BUFFER_BIT,
                glow::NEAREST,
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        Ok(())
    }
}

impl Drop for Copier {
    fn drop(&mut self) {
        // SAFETY: the host's context is current and the framebuffers are its own.
        unsafe {
            self.gl.delete_framebuffer(self.source);
            self.gl.delete_framebuffer(self.destination);
        }
    }
}

#[cfg(test)]
mod tests;
