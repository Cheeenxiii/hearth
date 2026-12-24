//! The version of OpenGL ES that the driver offers a client of the compositor.
#![allow(unsafe_code)]

use std::ffi::c_void;

use anyhow::Context as _;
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

/// The latest version of which the driver makes a context, as an engine asks for one.
pub fn latest(connection: &Connection) -> anyhow::Result<OpenGlEs> {
    let egl = egl::Instance::new(egl::Static);
    let native_display = connection.backend().display_ptr().cast::<c_void>();
    // SAFETY: the pointer is the live `wl_display` of `connection`, which outlives the use of
    // EGL below, and the platform matches it.
    let display =
        unsafe { egl.get_platform_display(PLATFORM_WAYLAND, native_display, &[egl::ATTRIB_NONE]) }
            .context("no EGL display for the Wayland connection")?;
    egl.initialize(display).context("cannot initialize EGL")?;
    egl.bind_api(egl::OPENGL_ES_API)
        .context("EGL has no OpenGL ES")?;
    let latest = VERSIONS
        .into_iter()
        .find_map(|(version, renders)| offers(&egl, display, version, renders).transpose())
        .context("the driver makes no context of OpenGL ES")?;
    egl.terminate(display).context("cannot leave EGL")?;
    latest
}

/// `version`, if the driver makes a context of it. An error that does not say that the
/// version is what it lacks is one.
fn offers(
    egl: &egl::Instance<egl::Static>,
    display: egl::Display,
    version: OpenGlEs,
    renders: egl::Int,
) -> anyhow::Result<Option<OpenGlEs>> {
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
        Ok(_) => Ok(Some(version)),
        Err(egl::Error::BadMatch | egl::Error::BadConfig) => Ok(None),
        Err(error) => Err(error).with_context(|| format!("cannot try OpenGL ES {version}")),
    }
}
