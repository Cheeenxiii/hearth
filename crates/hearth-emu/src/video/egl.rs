//! The OpenGL ES context drawing to the game's Wayland surface.
//!
//! EGL takes raw Wayland pointers, so this module is the only place that
//! hands them over.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::rc::Rc;

use anyhow::Context as _;
use khronos_egl as egl;
use wayland_client::Connection;
use wayland_client::Proxy;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_egl::WlEglSurface;

/// `EGL_PLATFORM_WAYLAND_KHR`, from `EGL_KHR_platform_wayland`.
const PLATFORM_WAYLAND: egl::Enum = 0x31D8;

type Instance = egl::Instance<egl::Static>;

/// An OpenGL ES 3 context, current on this thread, bound to one surface.
pub struct Gpu {
    egl: Instance,
    display: egl::Display,
    context: egl::Context,
    surface: egl::Surface,
    // Outlives `surface`, which draws into it.
    window: WlEglSurface,
    gl: Rc<glow::Context>,
    // Keeps the `wl_display` that `display` uses open; dropped last.
    _connection: Connection,
}

impl Gpu {
    /// Creates the context for `surface`, at `width` x `height` pixels.
    pub fn new(
        connection: &Connection,
        surface: &WlSurface,
        width: i32,
        height: i32,
    ) -> anyhow::Result<Gpu> {
        let egl = Instance::new(egl::Static);
        let native_display = connection.backend().display_ptr().cast::<c_void>();
        // SAFETY: the pointer is the live `wl_display` of `connection`, which
        // `Gpu` keeps open until after EGL is terminated; the platform
        // matches it.
        let display = unsafe {
            egl.get_platform_display(PLATFORM_WAYLAND, native_display, &[egl::ATTRIB_NONE])
        }
        .context("no EGL display for the Wayland connection")?;
        egl.initialize(display).context("cannot initialize EGL")?;
        egl.bind_api(egl::OPENGL_ES_API)
            .context("EGL has no OpenGL ES")?;
        let config = egl
            .choose_first_config(
                display,
                &[
                    egl::SURFACE_TYPE,
                    egl::WINDOW_BIT,
                    egl::RENDERABLE_TYPE,
                    egl::OPENGL_ES3_BIT,
                    egl::RED_SIZE,
                    8,
                    egl::GREEN_SIZE,
                    8,
                    egl::BLUE_SIZE,
                    8,
                    egl::NONE,
                ],
            )
            .context("cannot choose an EGL configuration")?
            .context("no EGL configuration renders OpenGL ES 3 to a window")?;
        let context = egl
            .create_context(
                display,
                config,
                None,
                &[egl::CONTEXT_MAJOR_VERSION, 3, egl::NONE],
            )
            .context("cannot create an OpenGL ES 3 context")?;
        let window = WlEglSurface::new(surface.id(), width, height)
            .context("cannot create the EGL window")?;
        // SAFETY: `window` is a `wl_egl_window` of the same Wayland
        // connection as `display`, and outlives the EGL surface (field order
        // and `Drop`).
        let egl_surface =
            unsafe { egl.create_window_surface(display, config, window.ptr().cast_mut(), None) }
                .context("cannot create the EGL window surface")?;
        egl.make_current(display, Some(egl_surface), Some(egl_surface), Some(context))
            .context("cannot make the OpenGL ES context current")?;
        // Presentation is paced by `wl_surface.frame`; a swap never waits.
        egl.swap_interval(display, 0)
            .context("cannot disable the swap interval")?;
        // SAFETY: the context is current on this thread for the life of
        // `Gpu`, and the loader returns its functions.
        let gl = Rc::new(unsafe {
            glow::Context::from_loader_function(|name| {
                egl.get_proc_address(name)
                    .map_or(std::ptr::null(), |f| f as *const c_void)
            })
        });
        Ok(Gpu {
            egl,
            display,
            context,
            surface: egl_surface,
            window,
            gl,
            _connection: connection.clone(),
        })
    }

    pub fn gl(&self) -> &glow::Context {
        &self.gl
    }

    /// The same context, for objects that delete themselves with it.
    pub fn shared_gl(&self) -> &Rc<glow::Context> {
        &self.gl
    }

    /// Resizes the surface; takes effect at the next swap.
    pub fn resize(&self, width: i32, height: i32) {
        self.window.resize(width, height, 0, 0);
    }

    /// Presents the frame drawn since the last swap and commits the surface.
    pub fn swap(&self) -> anyhow::Result<()> {
        self.egl
            .swap_buffers(self.display, self.surface)
            .context("cannot present a frame")
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        // Errors are irrelevant here: the process is leaving the display.
        let _ = self.egl.make_current(self.display, None, None, None);
        let _ = self.egl.destroy_surface(self.display, self.surface);
        let _ = self.egl.destroy_context(self.display, self.context);
        let _ = self.egl.terminate(self.display);
    }
}
