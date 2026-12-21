//! Display backends.
//!
//! The DRM backend drives real connectors through KMS, with a logind seat
//! and libinput. The headless backend drives virtual outputs of any size and
//! orientation, renders them in memory and captures them exactly; it is the
//! level 2 test bench. Both render the same scene.

pub mod control;
pub mod drm;
pub mod headless;

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::output::Output;

use crate::layout::Layer;
use crate::state::{FrameId, Hearth};

pub enum Backend {
    Drm(drm::Drm),
    Headless(headless::Headless),
}

/// What became of a frame requested for an output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderOutcome {
    /// The frame was submitted; the backend calls `Hearth::frame_done` with
    /// its id once it is on screen.
    Submitted,
    /// Nothing changed since the last frame.
    NoDamage,
    /// The display is not ours (another session is active); nothing is
    /// drawn until the backend queues a redraw on its return.
    Inactive,
}

impl Backend {
    pub fn render(
        &mut self,
        hearth: &mut Hearth,
        output: &Output,
        frame: FrameId,
        layers: &[Layer],
    ) -> anyhow::Result<RenderOutcome> {
        match self {
            Backend::Drm(drm) => drm.render(hearth, output, frame, layers),
            Backend::Headless(headless) => headless.render(hearth, output, frame, layers),
        }
    }

    /// Imports a client dmabuf into the renderer; false if it cannot be used.
    pub fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        match self {
            Backend::Drm(drm) => drm.import_dmabuf(dmabuf),
            Backend::Headless(_) => false,
        }
    }
}
