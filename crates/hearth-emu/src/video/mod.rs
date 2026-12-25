//! The game's windows: a fullscreen toplevel for each screen of the console,
//! drawn with OpenGL ES.

mod egl;
mod fill;
mod hardware;
#[cfg(test)]
mod headless;
pub mod layout;
mod marker;
mod original;
mod pass;
mod power_on;
mod renderer;
mod rendering;
mod screen;
mod screens;
mod split;
mod timer;

pub use self::egl::{Description, Gpu};
pub use self::hardware::CoreContext;
pub use self::original::Cache;
pub use self::rendering::{Game, Kind, frame_period};
pub use self::screen::{OutputGeometry, Screen};
pub use self::screens::{Presentation, Screens};
pub use self::split::{SCREENS, Split, TOUCH_SCREEN};

use std::rc::Rc;

use anyhow::Context as _;
use hearth_engine::PictureSettings;
use wayland_client::QueueHandle;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel};

use self::egl::Surface;
use self::marker::Marker;
use self::power_on::PowerOn;
use self::renderer::Renderer;
use self::rendering::{Inputs, Level, Rendering, State};
use self::screen::Panel;
use crate::libretro::{Frame, Geometry, HardwareFrame};
use crate::touch::{Mark, Point};

/// The toplevel of one screen.
// Fields drop in order: the EGL surface goes before the Wayland surface it
// draws into.
struct Window {
    renderer: Renderer,
    /// Draws the stylus, on a touch screen.
    marker: Option<Marker>,
    surface: Surface,
    toplevel: Toplevel,
    geometry: Geometry,
    /// Size from the latest toplevel configure; zero lets the window pick.
    requested: (u32, u32),
    size: (u32, u32),
    game: Game,
    power_on: PowerOn,
    cache: Rc<Cache>,
    /// The rendering of "Original screen", for the inputs it was settled on.
    settled: Option<Settled>,
}

/// What the game keeps of its settled "Original screen".
struct Settled {
    /// What the settlement depends on, besides the frame period, which a
    /// game keeps.
    inputs: Inputs,
    state: State,
}

struct Toplevel {
    surface: WlSurface,
    xdg_surface: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
}

impl Drop for Toplevel {
    fn drop(&mut self) {
        self.toplevel.destroy();
        self.xdg_surface.destroy();
        self.surface.destroy();
    }
}

/// A toplevel whose first configure has arrived, before it can draw.
pub struct Configured {
    pub surface: WlSurface,
    pub xdg_surface: xdg_surface::XdgSurface,
    pub toplevel: xdg_toplevel::XdgToplevel,
    /// Size of the toplevel configure, zero when the compositor leaves it
    /// to the client.
    pub requested: (u32, u32),
    pub serial: u32,
}

/// Why the window cannot draw.
#[derive(Debug, thiserror::Error)]
pub enum WindowError {
    #[error("the GPU cannot draw the game: {0:#}")]
    Gpu(anyhow::Error),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl Window {
    /// Acknowledges the first configure and sets up drawing at its size.
    fn new(
        gpu: &Rc<Gpu>,
        configured: Configured,
        geometry: Geometry,
        touch_screen: bool,
        presentation: &Presentation,
    ) -> Result<Window, WindowError> {
        let size = window_size(configured.requested, geometry);
        let (width, height) = to_i32(size)?;
        configured.xdg_surface.ack_configure(configured.serial);
        let surface =
            Surface::new(gpu, &configured.surface, width, height).map_err(WindowError::Gpu)?;
        let gl = surface.gl();
        let renderer = Renderer::new(gl, presentation.format).map_err(WindowError::Gpu)?;
        let marker = touch_screen
            .then(|| Marker::new(gl))
            .transpose()
            .map_err(WindowError::Gpu)?;
        Ok(Window {
            renderer,
            marker,
            surface,
            toplevel: Toplevel {
                surface: configured.surface,
                xdg_surface: configured.xdg_surface,
                toplevel: configured.toplevel,
            },
            geometry,
            requested: configured.requested,
            size,
            game: presentation.game,
            power_on: PowerOn::new(),
            cache: Rc::clone(&presentation.cache),
            settled: None,
        })
    }

    /// Records the size of a toplevel configure, applied by the next
    /// `xdg_surface.configure`.
    fn request_size(&mut self, width: i32, height: i32) {
        self.requested = (
            u32::try_from(width).unwrap_or(0),
            u32::try_from(height).unwrap_or(0),
        );
    }

    /// Applies the configure sequence `serial`; the next frame drawn has
    /// the new size.
    fn configure(&mut self, serial: u32) -> anyhow::Result<()> {
        self.toplevel.xdg_surface.ack_configure(serial);
        let size = window_size(self.requested, self.geometry);
        if size != self.size {
            let (width, height) = to_i32(size)?;
            self.surface.resize(width, height);
            self.size = size;
        }
        Ok(())
    }

    fn set_geometry(&mut self, geometry: Geometry) {
        self.geometry = geometry;
    }

    /// The picture's place on the output.
    fn picture_rect(&self, settings: PictureSettings) -> layout::Rect {
        layout::picture(self.size, self.geometry.aspect, settings.fill_screen)
    }

    /// Settles what "Original screen" draws for this game, on `screen`: the
    /// screen and its level for the game's picture, as drawn on it. A call
    /// whose inputs are those it settled on changes nothing; with others,
    /// which come when the game moves to another output, or its output, its
    /// picture or the lines of its frame change, the chain is built again, and
    /// a level that is known for them is taken without measuring. The GPU
    /// measures itself with the latest frame, so the core must have drawn one.
    /// A game whose system has no screen of its own draws as "Soft", and so does
    /// one whose screen cannot be built.
    fn settle(&mut self, settings: PictureSettings, screen: Screen) {
        let Some(kind) = self.game.kind else {
            return;
        };
        let rect = self.picture_rect(settings);
        let inputs = self.inputs(screen, rect);
        if self
            .settled
            .as_ref()
            .is_some_and(|settled| settled.inputs == inputs)
        {
            return;
        }
        let picture = original::Picture {
            size: (rect.width, rect.height),
            origin_x: rect.x,
        };
        let state = match self.renderer.settle(
            self.surface.gl(),
            kind,
            &inputs,
            picture,
            self.game.frame_period,
            &self.cache,
        ) {
            Ok(state) => state,
            Err(error) => {
                tracing::error!("cannot settle the original screen: {error:#}");
                State::Unavailable
            }
        };
        let (kind, level) = match state {
            State::Television(level) => ("television", Some(level)),
            State::Lcd => ("lcd", None),
            State::Unavailable => ("unavailable", None),
        };
        tracing::info!(
            screen = kind,
            level = level.map_or("none", Level::name),
            built_in_panel = screen.panel == Panel::BuiltIn,
            subpixel = screen.subpixel.name(),
            "original screen settled"
        );
        self.settled = Some(Settled { inputs, state });
    }

    fn inputs(&self, screen: Screen, picture: layout::Rect) -> Inputs {
        Inputs::new(
            self.game.kind,
            (self.geometry.width, self.geometry.height),
            (picture.width, picture.height),
            screen,
        )
    }

    /// What the picture is drawn as, now that it is settled.
    fn rendering(&self, picture: layout::Rect) -> Rendering {
        match &self.settled {
            Some(settled) => {
                rendering::choose(&self.inputs(settled.inputs.screen, picture), settled.state)
            }
            None => Rendering::Soft,
        }
    }

    /// Takes a frame from the core into the GPU.
    fn upload(&mut self, frame: &Frame<'_>) -> anyhow::Result<()> {
        if self.power_on.hides(frame) {
            let black = Frame {
                pixels: &vec![0; frame.pixels.len()],
                ..*frame
            };
            return self.renderer.upload(self.surface.gl(), &black);
        }
        self.renderer.upload(self.surface.gl(), frame)
    }

    /// Takes `region` of a frame the core drew with the GPU.
    fn copy(&mut self, frame: &HardwareFrame, region: layout::Rect) -> anyhow::Result<()> {
        self.renderer.copy(self.surface.gl(), frame, region)
    }

    /// Tells that one frame of the game passed, whether the core drew one or
    /// not: the slow pixels of a handheld move with the game, at any refresh
    /// rate of the display.
    fn frame_passed(&mut self) {
        self.renderer.frame_passed();
        self.power_on.frame_passed(self.game.frame_period);
    }

    /// Tells that the game is paused on its latest frame: slow pixels have
    /// settled on it in the next picture drawn.
    fn frame_stays(&mut self) {
        self.renderer.frame_stays();
    }

    /// The point (`x`, `y`) of the surface in parts of the picture shown.
    fn picture_part(&self, settings: PictureSettings, x: f64, y: f64) -> Point {
        self.picture_rect(settings).part(x, y)
    }

    /// Draws the latest frame, with `mark` on it, for the next [`commit`].
    ///
    /// [`commit`]: Window::commit
    fn draw(&mut self, settings: PictureSettings, mark: Option<Mark>) -> anyhow::Result<()> {
        let picture = self.picture_rect(settings);
        let rendering = self.rendering(picture);
        self.surface.make_current()?;
        self.renderer
            .draw(self.surface.gl(), self.size, picture, settings, rendering)?;
        if let (Some(marker), Some(mark)) = (&self.marker, mark) {
            marker.draw(self.size.1, picture, mark);
        }
        Ok(())
    }

    /// Commits the frame drawn. With `paced`, asks for the frame callback that
    /// drives the next frame first.
    fn commit<D>(&self, queue: &QueueHandle<D>, paced: bool) -> anyhow::Result<()>
    where
        D: wayland_client::Dispatch<wayland_client::protocol::wl_callback::WlCallback, ()>
            + 'static,
    {
        if paced {
            self.toplevel.surface.frame(queue, ());
        }
        self.surface.swap()
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // The renderer deletes its objects, which needs the context current.
        // Without it they go with the context, at the end of the process.
        let _ = self.surface.make_current();
    }
}

/// A fullscreen toplevel always gets the output size; without one, the
/// game's native size is the only meaningful choice.
fn window_size(requested: (u32, u32), geometry: Geometry) -> (u32, u32) {
    match requested {
        (0, _) | (_, 0) => (geometry.width.max(1), geometry.height.max(1)),
        size => size,
    }
}

fn to_i32(size: (u32, u32)) -> anyhow::Result<(i32, i32)> {
    Ok((
        i32::try_from(size.0).context("window width")?,
        i32::try_from(size.1).context("window height")?,
    ))
}
