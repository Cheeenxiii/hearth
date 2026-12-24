//! A core's drawing and the host's copy of it, on a headless context like the one the host
//! draws its window with.

use super::*;
use crate::video::headless::Headless;

/// Two screens, one above the other, the lower one narrower and centred.
const SIZE: (u32, u32) = (40, 48);
const UPPER: Rect = Rect {
    x: 0,
    y: 0,
    width: 40,
    height: 24,
};
const LOWER: Rect = Rect {
    x: 4,
    y: 24,
    width: 32,
    height: 24,
};
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// The host, and what is current while it draws.
struct Host {
    headless: Headless,
    egl: Instance,
    context: egl::Context,
}

impl Host {
    fn new() -> anyhow::Result<Host> {
        let headless = Headless::new()?;
        let egl = Instance::new(egl::Static);
        Ok(Host {
            context: Current::get(&egl)?.context,
            headless,
            egl,
        })
    }

    fn is_current(&self) -> bool {
        self.egl.get_current_context() == Some(self.context)
            && self.egl.get_current_surface(egl::DRAW).is_some()
    }

    /// Copies `region` of `frame` and reads the copy back, top row first.
    fn copied(&self, frame: &HardwareFrame, region: Rect) -> anyhow::Result<Vec<[u8; 4]>> {
        let gl = &self.headless.gl;
        // SAFETY: the context is current and the objects are its own.
        unsafe {
            let texture = create_texture(gl, glow::RGBA8, (region.width, region.height))?;
            Copier::new(gl)?.copy(frame, region, texture)?;
            let framebuffer = gl.create_framebuffer().map_err(anyhow::Error::msg)?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            let mut bytes = vec![0; (region.width * region.height * 4) as usize];
            gl.read_pixels(
                0,
                0,
                region.width as i32,
                region.height as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut bytes)),
            );
            gl.delete_framebuffer(framebuffer);
            gl.delete_texture(texture);
            let (pixels, _) = bytes.as_chunks::<4>();
            Ok(pixels.to_vec())
        }
    }
}

/// Fills `area` of the core's picture, as a core with a bottom-left origin does, and leaves
/// the scissor test on.
fn fill(core: &CoreContext, area: Rect, colour: [u8; 4]) {
    let [red, green, blue, alpha] = colour.map(|channel| f32::from(channel) / 255.0);
    let gl = &core.gl;
    // SAFETY: the core's context is current and the framebuffer is its own.
    unsafe {
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(core.framebuffer));
        gl.enable(glow::SCISSOR_TEST);
        gl.scissor(
            area.x as i32,
            (SIZE.1 - area.y - area.height) as i32,
            area.width as i32,
            area.height as i32,
        );
        gl.clear_color(red, green, blue, alpha);
        gl.clear(glow::COLOR_BUFFER_BIT);
    }
}

fn frame(core: &CoreContext) -> HardwareFrame {
    HardwareFrame {
        texture: core.texture(),
        size: SIZE,
        bottom_left_origin: true,
    }
}

#[test]
fn each_screen_is_copied_upright_from_the_core_s_framebuffer() -> anyhow::Result<()> {
    let host = Host::new()?;
    let mut core = CoreContext::new((3, 2), SIZE, true)?;
    assert!(host.is_current());
    for (upper, lower) in [(RED, GREEN), (GREEN, RED)] {
        core.enter()?;
        assert!(!host.is_current());
        fill(&core, UPPER, upper);
        fill(&core, LOWER, lower);
        // The first row of the lower screen.
        fill(&core, Rect { height: 1, ..LOWER }, BLUE);
        core.leave()?;
        assert!(host.is_current());

        let seen = host.copied(&frame(&core), UPPER)?;
        assert_eq!(seen, vec![upper; 40 * 24]);
        let seen = host.copied(&frame(&core), LOWER)?;
        assert_eq!(seen[..32], [BLUE; 32]);
        assert_eq!(seen[32..], vec![lower; 32 * 23]);
    }
    Ok(())
}

#[test]
fn the_gpu_times_the_frames_of_a_core_if_it_is_asked_to() -> anyhow::Result<()> {
    let host = Host::new()?;
    for timed in [true, false] {
        let mut core = CoreContext::new((3, 2), SIZE, timed)?;
        let mut times = 0;
        for _ in 0..20 {
            core.enter()?;
            fill(&core, UPPER, RED);
            core.leave()?;
            // Has the GPU finish the frame.
            host.copied(&frame(&core), UPPER)?;
            times += std::iter::from_fn(|| core.drawing_time()).count();
        }
        assert_eq!(times > 0, timed, "{times} times");
    }
    Ok(())
}

#[test]
fn a_picture_whose_first_row_is_the_top_one_is_not_turned() -> anyhow::Result<()> {
    let host = Host::new()?;
    let mut core = CoreContext::new((3, 0), SIZE, true)?;
    core.enter()?;
    fill(&core, UPPER, RED);
    fill(&core, LOWER, GREEN);
    core.leave()?;
    // The core filled from the bottom: seen from the top, the screens are swapped.
    let upright = HardwareFrame {
        bottom_left_origin: false,
        ..frame(&core)
    };
    let first = Rect { width: 32, ..LOWER };
    assert_eq!(
        host.copied(&upright, Rect { y: 0, ..first })?,
        vec![GREEN; 32 * 24]
    );
    assert_eq!(host.copied(&upright, first)?, vec![RED; 32 * 24]);
    Ok(())
}

#[test]
fn the_core_s_state_stays_in_its_context() -> anyhow::Result<()> {
    let host = Host::new()?;
    let mut core = CoreContext::new((3, 2), SIZE, true)?;
    core.enter()?;
    fill(&core, UPPER, RED);
    core.leave()?;
    // SAFETY: the host's context is current.
    assert!(!unsafe { host.headless.gl.is_enabled(glow::SCISSOR_TEST) });
    core.enter()?;
    // SAFETY: the core's context is current.
    assert!(unsafe { core.gl.is_enabled(glow::SCISSOR_TEST) });
    core.leave()?;
    drop(core);
    assert!(host.is_current());
    Ok(())
}

#[test]
fn the_context_has_the_version_and_the_functions_asked_for() -> anyhow::Result<()> {
    let host = Host::new()?;
    let mut core = CoreContext::new((3, 2), SIZE, true)?;
    core.enter()?;
    // SAFETY: the core's context is current.
    let version = unsafe {
        (
            core.gl.get_parameter_i32(glow::MAJOR_VERSION),
            core.gl.get_parameter_i32(glow::MINOR_VERSION),
        )
    };
    assert!(version >= (3, 2), "{version:?}");
    assert!(!core.proc_address(c"glDrawElementsBaseVertex").is_null());
    core.leave()?;
    assert!(CoreContext::new((9, 0), SIZE, true).is_err());
    assert!(host.is_current());
    Ok(())
}

#[test]
fn a_region_outside_the_picture_is_refused() -> anyhow::Result<()> {
    let host = Host::new()?;
    let core = CoreContext::new((3, 2), SIZE, true)?;
    let wide = Rect { x: 9, ..LOWER };
    assert!(host.copied(&frame(&core), wide).is_err());
    let overflowing = Rect {
        y: u32::MAX,
        ..LOWER
    };
    assert!(host.copied(&frame(&core), overflowing).is_err());
    Ok(())
}
