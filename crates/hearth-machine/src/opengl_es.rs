//! The version of OpenGL ES that the driver offers a client of the compositor, and what it says
//! of itself.
#![allow(unsafe_code)]

use std::ffi::c_void;

use anyhow::Context as _;
use glow::HasContext as _;
use hearth_machine_report::OpenGlEs;
use khronos_egl as egl;
use wayland_client::Connection;

/// `EGL_PLATFORM_WAYLAND_KHR`, from `EGL_KHR_platform_wayland`.
const PLATFORM_WAYLAND: egl::Enum = 0x31D8;

/// The versions, from the latest, each with the bit of the EGL configurations that render it.
const VERSIONS: [(OpenGlEs, egl::Int); 4] = [
    (OpenGlEs { major: 3, minor: 2 }, egl::OPENGL_ES3_BIT),
    (OpenGlEs { major: 3, minor: 1 }, egl::OPENGL_ES3_BIT),
    (OpenGlEs { major: 3, minor: 0 }, egl::OPENGL_ES3_BIT),
    (OpenGlEs { major: 2, minor: 0 }, egl::OPENGL_ES2_BIT),
];

/// The driver, with a context of the latest version of which it makes one, as an engine asks.
pub struct Driver<'a> {
    pub latest: OpenGlEs,
    egl: egl::Instance<egl::Static>,
    display: egl::Display,
    context: egl::Context,
    /// What `display` is on.
    _connection: &'a Connection,
}

impl Driver<'_> {
    pub fn of(connection: &Connection) -> anyhow::Result<Driver<'_>> {
        let egl = egl::Instance::new(egl::Static);
        let native_display = connection.backend().display_ptr().cast::<c_void>();
        // SAFETY: the pointer is the live `wl_display` of `connection`, which the
        // driver returned borrows, and the platform matches it.
        let display = unsafe {
            egl.get_platform_display(PLATFORM_WAYLAND, native_display, &[egl::ATTRIB_NONE])
        }
        .context("no EGL display for the Wayland connection")?;
        egl.initialize(display).context("cannot initialize EGL")?;
        egl.bind_api(egl::OPENGL_ES_API)
            .context("EGL has no OpenGL ES")?;
        let (latest, context) = VERSIONS
            .into_iter()
            .find_map(|(version, renders)| {
                let context = context(&egl, display, version, renders).transpose()?;
                Some(context.map(|context| (version, context)))
            })
            .context("the driver makes no context of OpenGL ES")??;
        Ok(Driver {
            latest,
            egl,
            display,
            context,
            _connection: connection,
        })
    }

    /// What it calls the GPU and itself.
    pub fn name(&self) -> anyhow::Result<String> {
        self.egl
            .make_current(self.display, None, None, Some(self.context))
            .context("cannot make the OpenGL ES context current")?;
        let function = |name: &str| {
            self.egl
                .get_proc_address(name)
                .map_or(std::ptr::null(), |function| function as *const c_void)
        };
        // SAFETY: the context is current on this thread, and its functions are called here only.
        let (gpu, version) = unsafe {
            let gl = glow::Context::from_loader_function(function);
            (
                gl.get_parameter_string(glow::RENDERER),
                gl.get_parameter_string(glow::VERSION),
            )
        };
        self.egl
            .make_current(self.display, None, None, None)
            .context("cannot release the OpenGL ES context")?;
        Ok(format!("{gpu}, {version}"))
    }
}

impl Drop for Driver<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.egl.terminate(self.display) {
            tracing::warn!("cannot leave EGL: {error}");
        }
    }
}

/// A context of `version`, if the driver makes one. An error that does not say that the
/// version is what it lacks is one.
fn context(
    egl: &egl::Instance<egl::Static>,
    display: egl::Display,
    version: OpenGlEs,
    renders: egl::Int,
) -> anyhow::Result<Option<egl::Context>> {
    let config = egl
        .choose_first_config(display, &[egl::RENDERABLE_TYPE, renders, egl::NONE])
        .context("cannot choose an EGL configuration")?;
    let Some(config) = config else {
        return Ok(None);
    };
    let attributes = [
        egl::CONTEXT_MAJOR_VERSION,
        version.major.cast_signed(),
        egl::CONTEXT_MINOR_VERSION,
        version.minor.cast_signed(),
        egl::NONE,
    ];
    match egl.create_context(display, config, None, &attributes) {
        Ok(context) => Ok(Some(context)),
        Err(egl::Error::BadMatch | egl::Error::BadConfig) => Ok(None),
        Err(error) => Err(error).with_context(|| format!("cannot try OpenGL ES {version}")),
    }
}
