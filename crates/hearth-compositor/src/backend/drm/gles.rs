//! EGL display and OpenGL ES renderer creation on a GBM device.
//!
//! Smithay marks both constructors `unsafe`; this module is the only place
//! that calls them.
#![allow(unsafe_code)]

use anyhow::Context;
use smithay::backend::allocator::gbm::GbmDevice;
use smithay::backend::drm::DrmDeviceFd;
use smithay::backend::egl::{EGLContext, EGLDisplay};
use smithay::backend::renderer::gles::GlesRenderer;

/// Creates a GLES renderer that draws into buffers of `gbm`.
pub fn renderer(gbm: &GbmDevice<DrmDeviceFd>) -> anyhow::Result<GlesRenderer> {
    // SAFETY: the compositor creates EGL displays only through smithay, so no
    // foreign code can terminate the display smithay tracks for this device.
    let display =
        unsafe { EGLDisplay::new(gbm.clone()) }.context("cannot create an EGL display")?;
    let context = EGLContext::new(&display).context("cannot create an EGL context")?;
    // SAFETY: the context was just created on this thread and is not current
    // on any other thread; the renderer becomes its only user.
    unsafe { GlesRenderer::new(context) }.context("cannot create the OpenGL ES renderer")
}
