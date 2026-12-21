//! The game's window: one fullscreen toplevel drawn with OpenGL ES.

mod egl;
mod fill;
pub mod layout;
mod renderer;
mod rendering;
mod screen;
mod settings;

pub use self::rendering::{Game, Kind};
pub use self::screen::{OutputGeometry, Screen};
pub use self::settings::{Picture, PictureSettings, Surround};

use anyhow::Context as _;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, QueueHandle};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel};

use self::egl::Gpu;
use self::renderer::Renderer;
use crate::libretro::{Frame, Geometry, PixelFormat};

// Fields drop in order: the EGL surface and context go before the Wayland
// surface they draw into. GL objects go with their context.
pub struct Window {
    renderer: Renderer,
    gpu: Gpu,
    toplevel: Toplevel,
    geometry: Geometry,
    /// Size from the latest toplevel configure; zero lets the window pick.
    requested: (u32, u32),
    size: (u32, u32),
    settings: PictureSettings,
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
    pub fn new(
        connection: &Connection,
        configured: Configured,
        format: PixelFormat,
        geometry: Geometry,
        settings: PictureSettings,
        game: Game,
        screen: Screen,
    ) -> Result<Window, WindowError> {
        let size = window_size(configured.requested, geometry);
        let (width, height) = to_i32(size)?;
        configured.xdg_surface.ack_configure(configured.serial);
        let gpu =
            Gpu::new(connection, &configured.surface, width, height).map_err(WindowError::Gpu)?;
        let renderer = Renderer::new(gpu.gl(), format).map_err(WindowError::Gpu)?;
        let picture = if settings.fill_screen {
            layout::stretch(size.0, size.1)
        } else {
            layout::fit(size.0, size.1, geometry.aspect)
        };
        let rendering = rendering::choose(&rendering::Inputs {
            kind: game.kind,
            frame: (geometry.width, geometry.height),
            picture: (picture.width, picture.height),
            screen,
            measured: None,
            frame_period: game.frame_period,
        });
        tracing::info!(?screen, ?rendering, "original screen decided");
        Ok(Window {
            renderer,
            gpu,
            toplevel: Toplevel {
                surface: configured.surface,
                xdg_surface: configured.xdg_surface,
                toplevel: configured.toplevel,
            },
            geometry,
            requested: configured.requested,
            size,
            settings,
        })
    }

    /// Records the size of a toplevel configure, applied by the next
    /// `xdg_surface.configure`.
    pub fn request_size(&mut self, width: i32, height: i32) {
        self.requested = (
            u32::try_from(width).unwrap_or(0),
            u32::try_from(height).unwrap_or(0),
        );
    }

    /// Applies the configure sequence `serial`; the next frame drawn has
    /// the new size.
    pub fn configure(&mut self, serial: u32) -> anyhow::Result<()> {
        self.toplevel.xdg_surface.ack_configure(serial);
        let size = window_size(self.requested, self.geometry);
        if size != self.size {
            let (width, height) = to_i32(size)?;
            self.gpu.resize(width, height);
            self.size = size;
        }
        Ok(())
    }

    pub fn set_geometry(&mut self, geometry: Geometry) {
        self.geometry = geometry;
    }

    pub fn settings(&self) -> PictureSettings {
        self.settings
    }

    /// Changes how the picture is drawn, from the next frame drawn.
    pub fn set_settings(&mut self, settings: PictureSettings) {
        self.settings = settings;
    }

    /// Takes a frame from the core into the GPU.
    pub fn upload(&mut self, frame: &Frame<'_>) -> anyhow::Result<()> {
        self.renderer.upload(self.gpu.gl(), frame)
    }

    /// Draws the latest frame and commits it. With `paced`, asks for the
    /// frame callback that drives the next frame first.
    pub fn present<D>(&mut self, queue: &QueueHandle<D>, paced: bool) -> anyhow::Result<()>
    where
        D: wayland_client::Dispatch<wayland_client::protocol::wl_callback::WlCallback, ()>
            + 'static,
    {
        let (width, height) = self.size;
        let picture = if self.settings.fill_screen {
            layout::stretch(width, height)
        } else {
            layout::fit(width, height, self.geometry.aspect)
        };
        self.renderer
            .draw(self.gpu.gl(), self.size, picture, self.settings)?;
        if paced {
            self.toplevel.surface.frame(queue, ());
        }
        self.gpu.swap()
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
