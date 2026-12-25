//! Cores that draw with the GPU.
//!
//! A core asks for a rendering context with `SET_HW_RENDER` while it loads its game. The
//! host answers whether it can provide one, then creates it, once it has a window, as a
//! [`HardwareContext`]: OpenGL ES of the version the core asked for, separate from the
//! host's own context, so that neither sees the other's state. The core draws into the
//! framebuffer of that context, which is current only while the core runs.
#![allow(unsafe_code)]

use std::ffi::{CStr, c_uint, c_void};
use std::num::NonZeroU32;
use std::time::Duration;

use super::ffi;

/// The context a core asked for.
#[derive(Clone, Copy, Debug)]
pub(super) struct HardwareRequest {
    /// Major and minor version of OpenGL ES.
    pub version: (u32, u32),
    pub(super) bottom_left_origin: bool,
    /// Tells the core that its context is new and current.
    pub(super) reset: unsafe extern "C" fn(),
    /// Tells the core that its context is about to go.
    pub(super) destroy: Option<unsafe extern "C" fn()>,
}

impl HardwareRequest {
    /// The request of a `SET_HW_RENDER`, or `None` for a context the host does not provide:
    /// it draws with OpenGL ES 3 itself, which shares textures with no other API.
    pub(super) fn from_raw(callback: &ffi::HwRenderCallback) -> Option<HardwareRequest> {
        let version = (callback.version_major, callback.version_minor);
        let version = match callback.context_type {
            // This type says OpenGL ES 3.0 without the version.
            ffi::HW_CONTEXT_OPENGLES3 if version == (0, 0) => (3, 0),
            ffi::HW_CONTEXT_OPENGLES3 | ffi::HW_CONTEXT_OPENGLES_VERSION => version,
            _ => return None,
        };
        if version.0 != 3 || callback.depth || callback.stencil {
            return None;
        }
        Some(HardwareRequest {
            version,
            bottom_left_origin: callback.bottom_left_origin,
            reset: callback.context_reset?,
            destroy: callback.context_destroy,
        })
    }
}

/// The rendering context of a core, and the framebuffer it draws into.
pub trait HardwareContext {
    /// Makes the context current on this thread, in place of the host's. What the core
    /// draws waits on the GPU for the host's reads of the previous frame. After an
    /// error the host's is still current.
    fn enter(&mut self) -> anyhow::Result<()>;
    /// Makes the host's context current again. What the host draws waits on the GPU for
    /// the frame. After an error it is current too, unless EGL refuses it.
    fn leave(&mut self) -> anyhow::Result<()>;
    /// The framebuffer's name in the core's context.
    fn framebuffer(&self) -> NonZeroU32;
    /// The texture the framebuffer draws into, whose name is the same in the host's
    /// context.
    fn texture(&self) -> NonZeroU32;
    /// Width and height of the texture in pixels.
    fn size(&self) -> (u32, u32);
    /// How long the GPU took to draw a frame, for each frame it was timed for, in order.
    fn drawing_time(&mut self) -> Option<Duration>;
    /// The address of a function of the context, null when it has none of this name.
    fn proc_address(&self, name: &CStr) -> *const c_void;
}

/// A frame a core drew with the GPU, for the host to copy before the core runs again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HardwareFrame {
    pub texture: NonZeroU32,
    /// Width and height of the picture, at the texture's origin.
    pub size: (u32, u32),
    /// The first row of the texture is the bottom of the picture, as OpenGL draws, not
    /// the top.
    pub bottom_left_origin: bool,
}

/// The context of a running core and what it drew in the call in progress.
pub(super) struct Hardware {
    pub context: Box<dyn HardwareContext>,
    /// Size of the picture drawn since [`HardwareContext::enter`].
    pub drawn: Option<(c_uint, c_uint)>,
}

impl Hardware {
    /// Takes the frame drawn since the core's context was entered, whose first row is
    /// the bottom one with `bottom_left_origin`.
    pub fn frame(&mut self, bottom_left_origin: bool) -> anyhow::Result<Option<HardwareFrame>> {
        let Some(size) = self.drawn.take() else {
            return Ok(None);
        };
        let texture_size = self.context.size();
        anyhow::ensure!(
            (1..=texture_size.0).contains(&size.0) && (1..=texture_size.1).contains(&size.1),
            "the core drew {size:?} pixels in a framebuffer of {texture_size:?}"
        );
        Ok(Some(HardwareFrame {
            texture: self.context.texture(),
            size,
            bottom_left_origin,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" fn notified() {}

    fn callback(context_type: c_uint, version: (u32, u32)) -> ffi::HwRenderCallback {
        ffi::HwRenderCallback {
            context_type,
            context_reset: Some(notified),
            get_current_framebuffer: None,
            get_proc_address: None,
            depth: false,
            stencil: false,
            bottom_left_origin: true,
            version_major: version.0,
            version_minor: version.1,
            cache_context: false,
            context_destroy: Some(notified),
            debug_context: false,
        }
    }

    #[test]
    fn opengl_es_3_is_provided_in_the_version_asked_for() {
        for kind in [ffi::HW_CONTEXT_OPENGLES3, ffi::HW_CONTEXT_OPENGLES_VERSION] {
            let request = HardwareRequest::from_raw(&callback(kind, (3, 2)));
            assert_eq!(request.map(|request| request.version), Some((3, 2)));
        }
        let unversioned = HardwareRequest::from_raw(&callback(ffi::HW_CONTEXT_OPENGLES3, (0, 0)));
        assert_eq!(unversioned.map(|request| request.version), Some((3, 0)));
    }

    #[test]
    fn other_contexts_are_refused() {
        // OpenGL, OpenGL ES 2, OpenGL core, OpenGL ES of no version, Vulkan.
        for (kind, version) in [
            (1, (2, 1)),
            (2, (2, 0)),
            (3, (4, 3)),
            (5, (0, 0)),
            (6, (1, 0)),
        ] {
            assert!(HardwareRequest::from_raw(&callback(kind, version)).is_none());
        }
        let depth = ffi::HwRenderCallback {
            depth: true,
            ..callback(ffi::HW_CONTEXT_OPENGLES3, (3, 2))
        };
        assert!(HardwareRequest::from_raw(&depth).is_none());
        let silent = ffi::HwRenderCallback {
            context_reset: None,
            ..callback(ffi::HW_CONTEXT_OPENGLES3, (3, 2))
        };
        assert!(HardwareRequest::from_raw(&silent).is_none());
    }

    struct Target;

    impl HardwareContext for Target {
        fn enter(&mut self) -> anyhow::Result<()> {
            Ok(())
        }
        fn leave(&mut self) -> anyhow::Result<()> {
            Ok(())
        }
        fn framebuffer(&self) -> NonZeroU32 {
            NonZeroU32::MIN
        }
        fn texture(&self) -> NonZeroU32 {
            NonZeroU32::MIN
        }
        fn size(&self) -> (u32, u32) {
            (400, 480)
        }
        fn drawing_time(&mut self) -> Option<Duration> {
            None
        }
        fn proc_address(&self, _name: &CStr) -> *const c_void {
            std::ptr::null()
        }
    }

    #[test]
    fn a_frame_is_taken_once_and_fits_the_framebuffer() -> anyhow::Result<()> {
        let mut hardware = Hardware {
            context: Box::new(Target),
            drawn: Some((400, 480)),
        };
        let frame = hardware.frame(true)?;
        assert_eq!(frame.map(|frame| frame.size), Some((400, 480)));
        assert_eq!(hardware.frame(true)?, None);
        for size in [(401, 480), (400, 481), (0, 480), (400, 0)] {
            hardware.drawn = Some(size);
            assert!(hardware.frame(true).is_err(), "{size:?}");
        }
        Ok(())
    }
}
