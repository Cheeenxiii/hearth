//! Display backends.
//!
//! The DRM backend drives real connectors through KMS, with a logind seat
//! and libinput. The headless backend drives virtual outputs of any size and
//! orientation, renders them in memory and captures them exactly; it is the
//! level 2 test bench. Both render the same scene.

pub mod control;
pub mod drm;
pub mod headless;
mod shared_memory;

use std::sync::Arc;
use std::time::Instant;

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};

use crate::capture::{Drawn, GpuBuffers, Request};
use crate::displays::{Description, DisplayDriver};
use crate::layout::Layer;
use crate::retained::ToplevelId;
use crate::state::{FrameId, Hearth};

pub use drm::Readback;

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

impl DisplayDriver for Backend {
    fn enable(
        &mut self,
        hearth: &mut Hearth,
        display: &Description,
        dark: bool,
    ) -> anyhow::Result<Output> {
        match self {
            Backend::Drm(drm) => drm.enable(hearth, display, dark),
            Backend::Headless(headless) => headless.enable(hearth, display, dark),
        }
    }

    fn disable(&mut self, output: &Output) {
        match self {
            Backend::Drm(drm) => drm.disable(output),
            Backend::Headless(headless) => headless.disable(output),
        }
    }
}

impl Backend {
    pub fn render(
        &mut self,
        hearth: &mut Hearth,
        output: &Output,
        frame: FrameId,
        layers: &[Layer],
        now: Instant,
    ) -> anyhow::Result<RenderOutcome> {
        match self {
            Backend::Drm(drm) => drm.render(hearth, output, frame, layers, now),
            Backend::Headless(headless) => headless.render(hearth, output, frame, layers, now),
        }
    }

    /// Whether the display is ours; while it is not, `render` draws nothing.
    pub fn is_active(&self) -> bool {
        match self {
            Backend::Drm(drm) => drm.is_active(),
            Backend::Headless(_) => true,
        }
    }

    /// Replaces the snapshot of toplevel `id` with the textures of the
    /// surface tree of `root`, with the root surface at `origin` in the
    /// frame.
    pub fn snapshot(&mut self, id: ToplevelId, root: &WlSurface, origin: Point<i32, Logical>) {
        match self {
            Backend::Drm(drm) => drm.snapshot(id, root, origin),
            Backend::Headless(headless) => headless.snapshot(id, root, origin),
        }
    }

    /// Whether the backend holds a snapshot of toplevel `id`. It stops
    /// holding all of them when its renderer is lost.
    pub fn holds_snapshot(&self, id: ToplevelId) -> bool {
        match self {
            Backend::Drm(drm) => drm.holds_snapshot(id),
            Backend::Headless(headless) => headless.holds_snapshot(id),
        }
    }

    /// Drops the snapshots of the toplevels for which `wanted` is false.
    pub fn retain_snapshots(&mut self, wanted: impl Fn(ToplevelId) -> bool) {
        match self {
            Backend::Drm(drm) => drm.retain_snapshots(wanted),
            Backend::Headless(headless) => headless.retain_snapshots(wanted),
        }
    }

    /// Turns `output` on or off. The core renders no frame for an output
    /// that is off.
    pub fn set_output_power(&mut self, output: &Output, on: bool) -> anyhow::Result<()> {
        match self {
            Backend::Drm(drm) => drm.set_output_power(output, on),
            Backend::Headless(_) => Ok(()),
        }
    }

    /// Imports a client dmabuf into the renderer; false if it cannot be used.
    pub fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        match self {
            Backend::Drm(drm) => drm.import_dmabuf(dmabuf),
            Backend::Headless(_) => false,
        }
    }

    /// The buffers of a GPU that `capture` draws to, besides shared memory.
    pub fn capture_buffers(&self) -> Option<Arc<GpuBuffers>> {
        match self {
            Backend::Drm(drm) => drm.capture_buffers(),
            Backend::Headless(_) => None,
        }
    }

    /// Draws the picture `request` describes to `buffer`, which is one of
    /// `capture_buffers` or shared memory of its size.
    pub fn capture(
        &mut self,
        hearth: &Hearth,
        request: Request<'_>,
        buffer: &WlBuffer,
    ) -> anyhow::Result<Drawn> {
        match self {
            Backend::Drm(drm) => drm.capture(hearth, request, buffer),
            Backend::Headless(headless) => headless.capture_game(hearth, request, buffer),
        }
    }

    /// Copies what the GPU has read back of a picture to `buffer`.
    pub fn read_back(&mut self, readback: &Readback, buffer: &WlBuffer) -> anyhow::Result<()> {
        match self {
            Backend::Drm(drm) => drm.read_back(readback, buffer),
            Backend::Headless(_) => anyhow::bail!("nothing is drawn by a GPU"),
        }
    }
}
