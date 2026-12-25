//! Virtual outputs rendered in memory.
//!
//! Each virtual output stands for a connector with a panel: a mode, a panel
//! orientation reported as the kernel would, and a framebuffer. Frames are
//! rendered with Pixman, so captures are exact and identical on every
//! machine. A control socket plugs and unplugs displays, touches their touch
//! screens and captures the framebuffers of those that are enabled. A virtual
//! output that is off renders no frame, so its captures show the last frame it
//! rendered: black, since outputs are turned off at the end of a fade to level
//! 0.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::str::FromStr;
use std::time::{Duration, Instant};

use anyhow::Context;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::backend::renderer::{Bind, ExportMem, Offscreen};
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::pixman::{FormatCode, Image};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Physical, Point, Rectangle, Size, Transform};

use crate::backend::{RenderOutcome, shared_memory};
use crate::capture::{Drawn, Request};
use crate::displays::{Description, DisplayDriver, Identity, is_panel_connector};
use crate::layout::Layer;
use crate::orientation::PanelOrientation;
use crate::retained::{Snapshots, ToplevelId};
use crate::scene::{self, BG_BASE};
use crate::state::{FrameId, Hearth};

/// Refresh rate of virtual outputs, in mHz.
const REFRESH_MHZ: i32 = 60_000;

/// A virtual connector: `NAME:WIDTHxHEIGHT[:PANEL-ORIENTATION]`, where the
/// size is the panel's native mode, before any rotation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualOutputSpec {
    pub name: String,
    pub mode: Size<i32, Physical>,
    pub orientation: PanelOrientation,
}

#[derive(Debug, thiserror::Error)]
pub enum SpecError {
    #[error("expected NAME:WIDTHxHEIGHT[:ORIENTATION], got `{0}`")]
    Syntax(String),
    #[error("invalid size `{0}`: expected two positive integers such as 1920x1080")]
    Size(String),
    #[error(transparent)]
    Orientation(#[from] crate::orientation::UnknownOrientation),
}

impl FromStr for VirtualOutputSpec {
    type Err = SpecError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut parts = s.split(':');
        let (Some(name), Some(size)) = (parts.next(), parts.next()) else {
            return Err(SpecError::Syntax(s.to_owned()));
        };
        let orientation = parts
            .next()
            .map(str::parse)
            .transpose()?
            .unwrap_or_default();
        if name.is_empty() || name.contains(char::is_whitespace) || parts.next().is_some() {
            return Err(SpecError::Syntax(s.to_owned()));
        }
        let invalid_size = || SpecError::Size(size.to_owned());
        let (w, h) = size.split_once('x').ok_or_else(invalid_size)?;
        let w: i32 = w.parse().map_err(|_| invalid_size())?;
        let h: i32 = h.parse().map_err(|_| invalid_size())?;
        if w <= 0 || h <= 0 {
            return Err(invalid_size());
        }
        Ok(VirtualOutputSpec {
            name: name.to_owned(),
            mode: Size::from((w, h)),
            orientation,
        })
    }
}

/// A display plugged into a virtual connector.
struct VirtualDisplay {
    spec: VirtualOutputSpec,
    touch_screen: Option<VirtualTouchScreen>,
}

/// The touch screen of a virtual display: the ids of the fingers down.
#[derive(Default)]
struct VirtualTouchScreen {
    fingers: BTreeSet<u16>,
}

pub struct Headless {
    renderer: PixmanRenderer,
    /// The displays plugged in, enabled or not.
    connected: Vec<VirtualDisplay>,
    outputs: Vec<VirtualOutput>,
    snapshots: Snapshots<PixmanRenderer>,
}

struct VirtualOutput {
    output: Output,
    framebuffer: Image<'static, 'static>,
    damage_tracker: OutputDamageTracker,
    /// Whether the framebuffer holds a frame, so its content survives as
    /// the base of the next one.
    has_frame: bool,
    /// When it was made: its refreshes are counted from there, as those of a display do
    /// not wait for a frame.
    since: Instant,
}

/// The first refresh after `now` of a display that began to refresh at `since`.
fn next_refresh(since: Instant, now: Instant) -> Instant {
    let rate = u128::from(REFRESH_MHZ.unsigned_abs());
    let refresh = now.duration_since(since).as_micros() * rate / 1_000_000_000 + 1;
    let after = (refresh * 1_000_000_000).div_ceil(rate);
    since + Duration::from_micros(u64::try_from(after).unwrap_or(u64::MAX))
}

impl Headless {
    pub fn new() -> anyhow::Result<Headless> {
        Ok(Headless {
            renderer: PixmanRenderer::new().context("cannot create the Pixman renderer")?,
            connected: Vec::new(),
            outputs: Vec::new(),
            snapshots: Snapshots::default(),
        })
    }

    /// Plugs a virtual display, whose EDID gives `identity` when it has one.
    pub fn connect(
        &mut self,
        hearth: &mut Hearth,
        spec: VirtualOutputSpec,
        identity: Option<Identity>,
    ) -> anyhow::Result<()> {
        if self.connected.iter().any(|c| c.spec.name == spec.name) {
            anyhow::bail!("output {} is already connected", spec.name);
        }
        let description = self.plug(spec, identity);
        hearth.displays_changed(self, &[], vec![description]);
        Ok(())
    }

    /// Plugs a virtual display in place of the one on its connector, faster
    /// than a scan of the connectors notices.
    pub fn replace(
        &mut self,
        hearth: &mut Hearth,
        spec: VirtualOutputSpec,
        identity: Option<Identity>,
    ) -> anyhow::Result<()> {
        let name = spec.name.clone();
        self.unplug(&name)?;
        let description = self.plug(spec, identity);
        hearth.displays_changed(self, &[name], vec![description]);
        Ok(())
    }

    /// Unplugs a virtual display. Its touch screen, if it has one, goes with
    /// it, as it does when `replace` swaps the display.
    pub fn disconnect(&mut self, hearth: &mut Hearth, name: &str) -> anyhow::Result<()> {
        self.unplug(name)?;
        hearth.displays_changed(self, &[name.to_owned()], Vec::new());
        Ok(())
    }

    fn plug(&mut self, spec: VirtualOutputSpec, identity: Option<Identity>) -> Description {
        let description = Description {
            connector: spec.name.clone(),
            built_in: is_panel_connector(&spec.name),
            identity,
        };
        self.connected.push(VirtualDisplay {
            spec,
            touch_screen: None,
        });
        description
    }

    fn unplug(&mut self, name: &str) -> anyhow::Result<()> {
        let index = self
            .connected
            .iter()
            .position(|c| c.spec.name == name)
            .with_context(|| format!("no output named {name}"))?;
        self.connected.remove(index);
        Ok(())
    }

    fn display_mut(&mut self, name: &str) -> anyhow::Result<&mut VirtualDisplay> {
        self.connected
            .iter_mut()
            .find(|c| c.spec.name == name)
            .with_context(|| format!("no output named {name}"))
    }

    fn touch_screen_mut(&mut self, name: &str) -> anyhow::Result<&mut VirtualTouchScreen> {
        self.display_mut(name)?
            .touch_screen
            .as_mut()
            .with_context(|| format!("output {name} has no touch screen"))
    }

    /// Gives the display `name` a touch screen.
    pub fn attach_touch_screen(&mut self, name: &str) -> anyhow::Result<()> {
        let display = self.display_mut(name)?;
        anyhow::ensure!(
            display.touch_screen.is_none(),
            "output {name} already has a touch screen"
        );
        display.touch_screen = Some(VirtualTouchScreen::default());
        Ok(())
    }

    /// Takes the touch screen of the display `name` away.
    pub fn detach_touch_screen(&mut self, name: &str) -> anyhow::Result<()> {
        self.touch_screen_mut(name)?;
        self.display_mut(name)?.touch_screen = None;
        Ok(())
    }

    /// Puts the finger `id` down on the touch screen of `name`. An id names
    /// one finger among those down on every touch screen.
    pub fn finger_down(&mut self, name: &str, id: u16) -> anyhow::Result<()> {
        let is_down = self
            .connected
            .iter()
            .filter_map(|c| c.touch_screen.as_ref())
            .any(|s| s.fingers.contains(&id));
        let screen = self.touch_screen_mut(name)?;
        anyhow::ensure!(!is_down, "finger {id} is already down");
        screen.fingers.insert(id);
        Ok(())
    }

    /// Checks that the finger `id` is down on the touch screen of `name`.
    pub fn finger_moved(&mut self, name: &str, id: u16) -> anyhow::Result<()> {
        let is_down = self.touch_screen_mut(name)?.fingers.contains(&id);
        anyhow::ensure!(is_down, "finger {id} is not down on {name}");
        Ok(())
    }

    /// Lifts the finger `id` from the touch screen of `name`.
    pub fn finger_up(&mut self, name: &str, id: u16) -> anyhow::Result<()> {
        let was_down = self.touch_screen_mut(name)?.fingers.remove(&id);
        anyhow::ensure!(was_down, "finger {id} is not down on {name}");
        Ok(())
    }

    /// Takes back the touches of `name`, and returns the ids they had.
    pub fn fingers_cancelled(&mut self, name: &str) -> anyhow::Result<BTreeSet<u16>> {
        let screen = self.touch_screen_mut(name)?;
        Ok(std::mem::take(&mut screen.fingers))
    }

    pub fn render(
        &mut self,
        hearth: &mut Hearth,
        output: &Output,
        frame: FrameId,
        layers: &[Layer],
        now: Instant,
    ) -> anyhow::Result<RenderOutcome> {
        let virtual_output = self
            .outputs
            .iter_mut()
            .find(|v| &v.output == output)
            .context("render requested for an unknown output")?;
        let elements = scene::output_elements(
            &mut self.renderer,
            hearth,
            output,
            layers,
            &self.snapshots,
            now,
        )?;

        let age = usize::from(virtual_output.has_frame);
        let mut framebuffer = self.renderer.bind(&mut virtual_output.framebuffer)?;
        let result = virtual_output.damage_tracker.render_output(
            &mut self.renderer,
            &mut framebuffer,
            age,
            &elements,
            BG_BASE,
        )?;
        if result.damage.is_none() {
            return Ok(RenderOutcome::NoDamage);
        }
        virtual_output.has_frame = true;
        let refresh = next_refresh(virtual_output.since, Instant::now());

        let output = output.clone();
        hearth
            .loop_handle
            .insert_source(Timer::from_deadline(refresh), move |_, _, state| {
                let now = state.hearth.clock.now().into();
                state.hearth.frame_done(&output, frame, Some(now));
                TimeoutAction::Drop
            })
            .map_err(|e| e.error)?;
        Ok(RenderOutcome::Submitted)
    }

    /// Draws a picture of the game to `buffer`, which is shared memory.
    pub fn capture_game(
        &mut self,
        hearth: &Hearth,
        mut request: Request<'_>,
        buffer: &WlBuffer,
    ) -> anyhow::Result<Drawn> {
        let size = request.size;
        let elements = scene::game_elements(&mut self.renderer, hearth, request.game, size);
        let Some(damage) = request.damage(&elements)? else {
            return Ok(Drawn::Nothing);
        };
        let size = size.to_buffer(1, Transform::Normal);
        let mut picture: Image<'_, '_> = self.renderer.create_buffer(Fourcc::Xrgb8888, size)?;
        let mut framebuffer = self.renderer.bind(&mut picture)?;
        // Pixman has drawn when it returns: there is no fence.
        let _ = request.draw(&mut self.renderer, &mut framebuffer, &elements)?;
        let region = Rectangle::from_size(size);
        let mapping = self
            .renderer
            .copy_framebuffer(&framebuffer, region, Fourcc::Xrgb8888)?;
        shared_memory::write(buffer, self.renderer.map_texture(&mapping)?)?;
        Ok(Drawn::Finished { damage })
    }

    pub fn snapshot(&mut self, id: ToplevelId, root: &WlSurface, origin: Point<i32, Logical>) {
        self.snapshots.take(&mut self.renderer, id, root, origin);
    }

    pub fn holds_snapshot(&self, id: ToplevelId) -> bool {
        self.snapshots.holds(id)
    }

    pub fn retain_snapshots(&mut self, wanted: impl Fn(ToplevelId) -> bool) {
        self.snapshots.retain(wanted);
    }

    /// Writes the last frame of `name`, as scanned out (panel orientation
    /// included), to `path` as an 8-bit RGBA PNG.
    pub fn capture(&mut self, name: &str, path: &Path) -> anyhow::Result<()> {
        let virtual_output = self
            .outputs
            .iter_mut()
            .find(|v| v.output.name() == name)
            .with_context(|| format!("no output named {name}"))?;
        anyhow::ensure!(
            virtual_output.has_frame,
            "output {name} has not shown a frame yet"
        );

        let width = virtual_output.framebuffer.width();
        let height = virtual_output.framebuffer.height();
        let region = Rectangle::from_size((width as i32, height as i32).into());
        let framebuffer = self.renderer.bind(&mut virtual_output.framebuffer)?;
        let mapping = self
            .renderer
            .copy_framebuffer(&framebuffer, region, Fourcc::Abgr8888)?;
        let pixels = self.renderer.map_texture(&mapping)?;

        let file =
            File::create(path).with_context(|| format!("cannot create {}", path.display()))?;
        let mut encoder = png::Encoder::new(BufWriter::new(file), width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(pixels)?;
        writer.finish()?;
        Ok(())
    }
}

impl DisplayDriver for Headless {
    /// The panel orientation is applied before the output is announced, as
    /// for a real connector.
    fn enable(
        &mut self,
        _hearth: &mut Hearth,
        display: &Description,
        _dark: bool,
    ) -> anyhow::Result<Output> {
        let spec = self
            .connected
            .iter()
            .map(|c| &c.spec)
            .find(|spec| spec.name == display.connector)
            .with_context(|| format!("no display on {}", display.connector))?;
        let framebuffer = Image::new(
            FormatCode::X8R8G8B8,
            spec.mode.w as usize,
            spec.mode.h as usize,
            true,
        )
        .with_context(|| {
            format!(
                "cannot allocate a {}x{} framebuffer",
                spec.mode.w, spec.mode.h
            )
        })?;

        let output = Output::new(
            spec.name.clone(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "Hearth".into(),
                model: "Virtual output".into(),
            },
        );
        let mode = Mode {
            size: spec.mode,
            refresh: REFRESH_MHZ,
        };
        output.add_mode(mode);
        output.set_preferred(mode);
        output.change_current_state(
            Some(mode),
            Some(spec.orientation.transform()),
            Some(Scale::Integer(1)),
            None,
        );

        self.outputs.push(VirtualOutput {
            damage_tracker: OutputDamageTracker::from_output(&output),
            output: output.clone(),
            framebuffer,
            has_frame: false,
            since: Instant::now(),
        });
        Ok(output)
    }

    fn disable(&mut self, output: &Output) {
        self.outputs.retain(|v| v.output != *output);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_specs() -> Result<(), SpecError> {
        let spec: VirtualOutputSpec = "eDP-1:800x1280:right-side-up".parse()?;
        assert_eq!(spec.name, "eDP-1");
        assert_eq!((spec.mode.w, spec.mode.h), (800, 1280));
        assert_eq!(spec.orientation, PanelOrientation::RightSideUp);

        let spec: VirtualOutputSpec = "HDMI-A-1:1920x1080".parse()?;
        assert_eq!(spec.orientation, PanelOrientation::Normal);
        Ok(())
    }

    #[test]
    fn a_display_refreshes_at_its_rate_whenever_a_frame_comes() {
        let since = Instant::now();
        let at = |micros| next_refresh(since, since + Duration::from_micros(micros)) - since;
        assert_eq!(at(0), Duration::from_micros(16_667));
        assert_eq!(at(16_666), Duration::from_micros(16_667));
        assert_eq!(at(16_667), Duration::from_micros(33_334));
        // An hour of frames, each asked for as the last is shown.
        let mut now = since;
        for _ in 0..60 * 3600 {
            now = next_refresh(since, now);
        }
        assert_eq!(now - since, Duration::from_secs(3600));
    }

    #[test]
    fn rejects_malformed_specs() {
        for spec in [
            "",
            "eDP-1",
            ":800x600",
            "eDP-1:800",
            "eDP-1:0x600",
            "eDP-1:-800x600",
            "eDP-1:800x600:sideways",
            "eDP-1:800x600:normal:extra",
            "e DP:800x600",
        ] {
            assert!(spec.parse::<VirtualOutputSpec>().is_err(), "{spec}");
        }
    }
}
