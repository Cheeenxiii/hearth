//! The version of OpenGL ES that the driver offers a client of the compositor.
#![allow(unsafe_code)]

use std::ffi::c_void;

use anyhow::Context as _;
use hearth_machine::OpenGlEs;
use khronos_egl as egl;
use wayland_client::Connection;

/// `EGL_PLATFORM_WAYLAND_KHR`, from `EGL_KHR_platform_wayland`.
const PLATFORM_WAYLAND: egl::Enum = 0x31D8;

/// The versions, from the latest.
const VERSIONS: [OpenGlEs; 3] = [
    OpenGlEs { major: 3, minor: 2 },
    OpenGlEs { major: 3, minor: 1 },
    OpenGlEs { major: 3, minor: 0 },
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
    let config = egl
        .choose_first_config(
            display,
            &[egl::RENDERABLE_TYPE, egl::OPENGL_ES3_BIT, egl::NONE],
        )
        .context("cannot choose an EGL configuration")?
        .context("no EGL configuration renders OpenGL ES 3")?;
    let latest = VERSIONS.into_iter().find(|version| {
        let attributes = [
            egl::CONTEXT_MAJOR_VERSION,
            version.major.cast_signed(),
            egl::CONTEXT_MINOR_VERSION,
            version.minor.cast_signed(),
            egl::NONE,
        ];
        egl.create_context(display, config, None, &attributes)
            .is_ok()
    });
    egl.terminate(display).context("cannot leave EGL")?;
    latest.context("the driver makes no context of OpenGL ES 3")
}
