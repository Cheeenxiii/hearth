//! EGL display and OpenGL ES renderer creation on a GBM device, and the
//! captures that the renderer draws.
//!
//! Smithay marks both constructors `unsafe`, and hands out OpenGL ES itself for
//! a flush; this module is the only place that calls them.
#![allow(unsafe_code)]

use anyhow::Context;
use smithay::backend::allocator::Fourcc;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::gbm::GbmDevice;
use smithay::backend::drm::DrmDeviceFd;
use smithay::backend::egl::fence::EGLFence;
use smithay::backend::egl::{EGLContext, EGLDisplay};
use smithay::backend::renderer::gles::{GlesMapping, GlesRenderbuffer, GlesRenderer, GlesTexture};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::{Bind, ContextId, ExportMem, Offscreen, Renderer};
use smithay::utils::{Rectangle, Transform};

use crate::capture::{Drawn, Request};
use crate::scene::OutputRenderElements;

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

/// A picture on its way from the GPU to memory.
pub struct Readback {
    /// The renderer that reads it, which a GPU taken away ends.
    context: ContextId<GlesTexture>,
    pixels: GlesMapping,
}

/// Has the GPU draw the picture that `elements` make to `target` or, without
/// one, to memory of its own that it then copies to where the processor reads
/// it.
pub fn capture(
    renderer: &mut GlesRenderer,
    request: &mut Request<'_>,
    elements: &[OutputRenderElements<GlesRenderer>],
    target: Option<Dmabuf>,
) -> anyhow::Result<Drawn> {
    let Some(damage) = request.damage(elements)? else {
        return Ok(Drawn::Nothing);
    };
    if let Some(mut dmabuf) = target {
        let mut framebuffer = renderer.bind(&mut dmabuf)?;
        let fence = request.draw(renderer, &mut framebuffer, elements)?;
        return Ok(Drawn::Underway {
            damage,
            fence,
            readback: None,
        });
    }
    let size = request.size.to_buffer(1, Transform::Normal);
    let mut picture: GlesRenderbuffer = renderer.create_buffer(Fourcc::Abgr8888, size)?;
    let mut framebuffer = renderer.bind(&mut picture)?;
    // The fence that counts comes after the copy.
    let _ = request.draw(renderer, &mut framebuffer, elements)?;
    let region = Rectangle::from_size(size);
    let pixels = renderer.copy_framebuffer(&framebuffer, region, Fourcc::Xrgb8888)?;
    Ok(Drawn::Underway {
        damage,
        fence: fence(renderer)?,
        readback: Some(Readback {
            context: renderer.context_id(),
            pixels,
        }),
    })
}

/// The pixels of `readback`, whose fence is signalled.
pub fn pixels<'a>(
    renderer: &'a mut GlesRenderer,
    readback: &'a Readback,
) -> anyhow::Result<&'a [u8]> {
    anyhow::ensure!(
        readback.context == renderer.context_id(),
        "the GPU that drew it is gone"
    );
    Ok(renderer.map_texture(&readback.pixels)?)
}

/// A fence after all that `renderer` was asked to draw.
fn fence(renderer: &mut GlesRenderer) -> anyhow::Result<SyncPoint> {
    let display = renderer.egl_context().display().clone();
    let fence = renderer.with_context(|gl| {
        let fence = EGLFence::create(&display);
        // SAFETY: the context is current, and a flush takes nothing.
        unsafe { gl.Flush() };
        fence
    })?;
    Ok(SyncPoint::from(fence.context("cannot create a fence")?))
}

/// On a renderer without a display, which Mesa offers without a GPU too.
#[cfg(test)]
mod tests {
    use std::time::Duration;

    use smithay::backend::egl::native::EGLSurfacelessDisplay;
    use smithay::backend::renderer::Color32F;
    use smithay::backend::renderer::damage::OutputDamageTracker;
    use smithay::backend::renderer::element::Kind;
    use smithay::backend::renderer::element::solid::{SolidColorBuffer, SolidColorRenderElement};
    use smithay::reexports::rustix::event::{PollFd, PollFlags, Timespec, poll};

    use super::*;

    fn surfaceless() -> anyhow::Result<GlesRenderer> {
        // SAFETY: as in `renderer`; the tests create no display otherwise.
        let display = unsafe { EGLDisplay::new(EGLSurfacelessDisplay) }?;
        let context = EGLContext::new(&display)?;
        // SAFETY: as in `renderer`.
        Ok(unsafe { GlesRenderer::new(context) }?)
    }

    fn wait(fence: &SyncPoint) -> anyhow::Result<()> {
        match fence.export() {
            Some(fd) => {
                let limit = Timespec::try_from(Duration::from_secs(10))?;
                let ready = poll(&mut [PollFd::new(&fd, PollFlags::IN)], Some(&limit))?;
                anyhow::ensure!(ready == 1, "the fence is not signalled");
            }
            None => fence.wait()?,
        }
        anyhow::ensure!(fence.is_reached());
        Ok(())
    }

    #[test]
    fn a_picture_is_read_back_from_its_top_row() -> anyhow::Result<()> {
        let mut renderer = surfaceless()?;
        let mut tracker = OutputDamageTracker::new((64, 48), 1.0, Transform::Normal);
        let mut request = Request {
            game: "game",
            size: (64, 48).into(),
            tracker: &mut tracker,
        };
        let red = SolidColorBuffer::new((16, 8), Color32F::new(1.0, 0.0, 0.0, 1.0));
        let corner =
            SolidColorRenderElement::from_buffer(&red, (4, 2), 1.0, 1.0, Kind::Unspecified);
        let elements = [OutputRenderElements::Solid(corner)];

        let drawn = capture(&mut renderer, &mut request, &elements, None)?;
        let Drawn::Underway {
            fence,
            readback: Some(readback),
            ..
        } = drawn
        else {
            anyhow::bail!("nothing is read back");
        };
        wait(&fence)?;
        let pixels = pixels(&mut renderer, &readback)?;
        assert_eq!(pixels.len(), 64 * 48 * 4);
        for (index, pixel) in pixels.chunks_exact(4).enumerate() {
            let (x, y) = (index % 64, index / 64);
            let is_red = (4..20).contains(&x) && (2..10).contains(&y);
            let want = [0, 0, if is_red { 255 } else { 0 }];
            assert_eq!(pixel[..3], want, "at {x}, {y}");
        }

        let again = capture(&mut renderer, &mut request, &elements, None)?;
        assert!(matches!(again, Drawn::Nothing));
        Ok(())
    }
}
