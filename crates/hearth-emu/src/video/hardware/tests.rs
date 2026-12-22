//! A core's drawing and the host's copy of it, on a headless context like the one the host
//! draws its window with.

use super::*;

/// `EGL_PLATFORM_SURFACELESS_MESA`.
const PLATFORM_SURFACELESS: egl::Enum = 0x31DD;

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

/// The host's context, with a surface.
struct Host {
    egl: Instance,
    current: Current,
    surface: egl::Surface,
    gl: Rc<glow::Context>,
}

impl Host {
    fn new() -> anyhow::Result<Host> {
        let egl = Instance::new(egl::Static);
        // SAFETY: the surfaceless platform takes no native display.
        let display = unsafe {
            egl.get_platform_display(
                PLATFORM_SURFACELESS,
                egl::DEFAULT_DISPLAY,
                &[egl::ATTRIB_NONE],
            )
        }?;
        egl.initialize(display)?;
        egl.bind_api(egl::OPENGL_ES_API)?;
        let config = egl
            .choose_first_config(
                display,
                &[
                    egl::SURFACE_TYPE,
                    egl::PBUFFER_BIT,
                    egl::RENDERABLE_TYPE,
                    egl::OPENGL_ES3_BIT,
                    egl::NONE,
                ],
            )?
            .context("no configuration renders OpenGL ES 3 off screen")?;
        let context = egl.create_context(
            display,
            config,
            None,
            &[egl::CONTEXT_MAJOR_VERSION, 3, egl::NONE],
        )?;
        let surface = egl.create_pbuffer_surface(
            display,
            config,
            &[egl::WIDTH, 1, egl::HEIGHT, 1, egl::NONE],
        )?;
        let current = Current {
            display,
            draw: Some(surface),
            read: Some(surface),
            context,
        };
        current.make(&egl)?;
        // SAFETY: the context is current, and the loader returns its functions.
        let gl = Rc::new(unsafe {
            glow::Context::from_loader_function(|name| {
                egl.get_proc_address(name)
                    .map_or(std::ptr::null(), |f| f as *const c_void)
            })
        });
        Ok(Host {
            egl,
            current,
            surface,
            gl,
        })
    }

    fn is_current(&self) -> bool {
        self.egl.get_current_context() == Some(self.current.context)
            && self.egl.get_current_surface(egl::DRAW) == Some(self.surface)
    }

    /// Copies `region` of `frame` and reads the copy back, top row first.
    fn copied(&self, frame: &HardwareFrame, region: Rect) -> anyhow::Result<Vec<[u8; 4]>> {
        // SAFETY: the context is current and the objects are its own.
        unsafe {
            let texture = create_texture(&self.gl, (region.width, region.height))?;
            Copier::new(&self.gl)?.copy(frame, region, texture)?;
            let framebuffer = self.gl.create_framebuffer().map_err(anyhow::Error::msg)?;
            self.gl
                .bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            self.gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            let mut bytes = vec![0; (region.width * region.height * 4) as usize];
            self.gl.read_pixels(
                0,
                0,
                region.width as i32,
                region.height as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut bytes)),
            );
            self.gl.delete_framebuffer(framebuffer);
            self.gl.delete_texture(texture);
            let (pixels, _) = bytes.as_chunks::<4>();
            Ok(pixels.to_vec())
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let display = self.current.display;
        let _ = self.egl.make_current(display, None, None, None);
        let _ = self.egl.destroy_surface(display, self.surface);
        let _ = self.egl.destroy_context(display, self.current.context);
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
    let mut core = CoreContext::new((3, 2), SIZE)?;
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
fn the_core_s_state_stays_in_its_context() -> anyhow::Result<()> {
    let host = Host::new()?;
    let mut core = CoreContext::new((3, 2), SIZE)?;
    core.enter()?;
    fill(&core, UPPER, RED);
    core.leave()?;
    // SAFETY: the host's context is current.
    assert!(!unsafe { host.gl.is_enabled(glow::SCISSOR_TEST) });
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
    let mut core = CoreContext::new((3, 2), SIZE)?;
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
    assert!(CoreContext::new((9, 0), SIZE).is_err());
    assert!(host.is_current());
    Ok(())
}

#[test]
fn a_region_outside_the_picture_is_refused() -> anyhow::Result<()> {
    let host = Host::new()?;
    let core = CoreContext::new((3, 2), SIZE)?;
    let wide = Rect { x: 9, ..LOWER };
    assert!(host.copied(&frame(&core), wide).is_err());
    let overflowing = Rect {
        y: u32::MAX,
        ..LOWER
    };
    assert!(host.copied(&frame(&core), overflowing).is_err());
    Ok(())
}
