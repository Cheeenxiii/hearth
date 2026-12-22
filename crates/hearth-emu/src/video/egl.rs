//! The OpenGL ES context, and the Wayland surfaces it draws to.
//!
//! EGL takes raw Wayland pointers, so this module is the only place that
//! hands them over.
#![allow(unsafe_code)]

use std::cell::Cell;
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

/// The OpenGL ES 3 context of the process, which draws to every [`Surface`].
pub struct Gpu {
    egl: Instance,
    display: egl::Display,
    config: egl::Config,
    context: egl::Context,
    /// The surface the context is current on.
    current: Cell<Option<egl::Surface>>,
    // Keeps the `wl_display` that `display` uses open; dropped last.
    _connection: Connection,
}

impl Gpu {
    /// Creates the context, current once a surface is made so.
    pub fn new(connection: &Connection) -> anyhow::Result<Gpu> {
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
        Ok(Gpu {
            egl,
            display,
            config,
            context,
            current: Cell::new(None),
            _connection: connection.clone(),
        })
    }

    fn make_current(&self, surface: egl::Surface) -> anyhow::Result<()> {
        if self.current.get() == Some(surface) {
            return Ok(());
        }
        self.egl
            .make_current(
                self.display,
                Some(surface),
                Some(surface),
                Some(self.context),
            )
            .context("cannot make the OpenGL ES context current")?;
        self.current.set(Some(surface));
        Ok(())
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        // Errors are irrelevant here: the process is leaving the display.
        let _ = self.egl.destroy_context(self.display, self.context);
        let _ = self.egl.terminate(self.display);
    }
}

/// A Wayland surface the context draws to. The objects made for one surface
/// belong to the context, and exist for the others too.
pub struct Surface {
    surface: egl::Surface,
    // Outlives `surface`, which draws into it.
    window: WlEglSurface,
    gl: Rc<glow::Context>,
    gpu: Rc<Gpu>,
}

impl Surface {
    /// Makes `surface` drawable at `width` x `height` pixels, and the context
    /// current on it.
    pub fn new(
        gpu: &Rc<Gpu>,
        surface: &WlSurface,
        width: i32,
        height: i32,
    ) -> anyhow::Result<Surface> {
        let window = WlEglSurface::new(surface.id(), width, height)
            .context("cannot create the EGL window")?;
        // SAFETY: `window` is a `wl_egl_window` of the same Wayland
        // connection as the display, and outlives the EGL surface (field
        // order and `Drop`).
        let egl_surface = unsafe {
            gpu.egl
                .create_window_surface(gpu.display, gpu.config, window.ptr().cast_mut(), None)
        }
        .context("cannot create the EGL window surface")?;
        gpu.make_current(egl_surface)?;
        // Presentation is paced by `wl_surface.frame`; a swap never waits.
        gpu.egl
            .swap_interval(gpu.display, 0)
            .context("cannot disable the swap interval")?;
        // SAFETY: the context is current on this thread, and the loader
        // returns its functions, which are called only while it is.
        let gl = Rc::new(unsafe {
            glow::Context::from_loader_function(|name| {
                gpu.egl
                    .get_proc_address(name)
                    .map_or(std::ptr::null(), |f| f as *const c_void)
            })
        });
        Ok(Surface {
            surface: egl_surface,
            window,
            gl,
            gpu: Rc::clone(gpu),
        })
    }

    /// Has the context draw to this surface.
    pub fn make_current(&self) -> anyhow::Result<()> {
        self.gpu.make_current(self.surface)
    }

    /// The context's functions, for objects that delete themselves with them.
    pub fn gl(&self) -> &Rc<glow::Context> {
        &self.gl
    }

    /// Resizes the surface; takes effect at the next swap.
    pub fn resize(&self, width: i32, height: i32) {
        self.window.resize(width, height, 0, 0);
    }

    /// Presents the frame drawn since the last swap and commits the surface.
    pub fn swap(&self) -> anyhow::Result<()> {
        self.make_current()?;
        self.gpu
            .egl
            .swap_buffers(self.gpu.display, self.surface)
            .context("cannot present a frame")
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        let gpu = &self.gpu;
        // Errors are irrelevant here: the process is leaving the display.
        if gpu.current.get() == Some(self.surface) {
            gpu.current.set(None);
            let _ = gpu.egl.make_current(gpu.display, None, None, None);
        }
        let _ = gpu.egl.destroy_surface(gpu.display, self.surface);
    }
}
