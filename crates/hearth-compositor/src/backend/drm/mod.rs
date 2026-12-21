//! DRM/KMS backend: the seat's primary GPU, its connectors and its input
//! devices.
//!
//! The seat is taken through libseat (logind), so the compositor runs
//! unprivileged in the user's session. Every connector connected at startup
//! is configured, panel orientation included, before `Drm::new` returns,
//! which is before the Wayland socket exists. Keyboards are read through
//! libinput; pointers and touch screens are ignored, since Hearth never
//! shows a cursor. System keys (volume, mute, brightness, power) and Super
//! are taken from the keyboard stream and sent to the shell.

mod gles;

use std::collections::HashMap;
use std::path::Path;
use std::sync::PoisonError;
use std::time::Instant;

use anyhow::Context;
use smithay::backend::allocator::Fourcc;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::gbm::{GbmAllocator, GbmBufferFlags, GbmDevice};
use smithay::backend::drm::compositor::FrameFlags;
use smithay::backend::drm::exporter::gbm::GbmFramebufferExporter;
use smithay::backend::drm::output::{DrmOutput, DrmOutputManager, DrmOutputRenderElements};
use smithay::backend::drm::{DrmDevice, DrmDeviceFd, DrmEvent, DrmNode, NodeType};
use smithay::backend::input::{Event, InputEvent, KeyState, KeyboardKeyEvent};
use smithay::backend::libinput::{LibinputInputBackend, LibinputSessionInterface};
use smithay::backend::renderer::ImportDma;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::session::libseat::LibSeatSession;
use smithay::backend::session::{Event as SessionEvent, Session};
use smithay::backend::udev::{self, UdevBackend, UdevEvent};
use smithay::input::keyboard::FilterResult;
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::drm::control::{Device as ControlDevice, ModeTypeFlags, connector, crtc};
use smithay::reexports::input::Libinput;
use smithay::reexports::rustix::fs::OFlags;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{DeviceFd, Logical, Point, SERIAL_COUNTER};
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::renderer::element::utils::select_dmabuf_feedback;
use smithay::backend::renderer::element::{
    RenderElementStates, default_primary_scanout_output_compare,
};
use smithay::desktop::utils::{
    surface_primary_scanout_output, update_surface_primary_scanout_output,
};
use smithay::reexports::wayland_protocols::wp::linux_dmabuf::zv1::server::zwp_linux_dmabuf_feedback_v1::TrancheFlags;
use smithay::wayland::dmabuf::{DmabufFeedback, DmabufFeedbackBuilder, DmabufGlobal};
use smithay_drm_extras::drm_scanner::{DrmScanEvent, DrmScanner};

use crate::backend::{Backend, RenderOutcome};
use crate::input::{self, ShellInput, SystemKey, UiAction};
use crate::layout::Layer;
use crate::orientation::PanelOrientation;
use crate::retained::{Snapshots, ToplevelId};
use crate::scene::{self, BG_BASE, OutputRenderElements};
use crate::state::{FrameId, Hearth, State};

/// Scan-out formats, in order of preference.
const COLOR_FORMATS: [Fourcc; 2] = [Fourcc::Xrgb8888, Fourcc::Argb8888];

type OutputManager = DrmOutputManager<
    GbmAllocator<DrmDeviceFd>,
    GbmFramebufferExporter<DrmDeviceFd>,
    FrameId,
    DrmDeviceFd,
>;
type GpuOutput =
    DrmOutput<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, FrameId, DrmDeviceFd>;

pub struct Drm {
    session: LibSeatSession,
    libinput: Libinput,
    /// The seat's primary GPU, the only one Hearth drives.
    primary_node: DrmNode,
    gpu: Option<Box<Gpu>>,
}

/// An opened GPU: its KMS device, renderer and lit connectors.
struct Gpu {
    outputs: OutputManager,
    renderer: GlesRenderer,
    /// The node clients render with.
    render_node: DrmNode,
    scanner: DrmScanner,
    surfaces: HashMap<crtc::Handle, Surface>,
    dmabuf_global: DmabufGlobal,
    notifier: RegistrationToken,
    /// Snapshots of the shell's home toplevels, whose textures belong to
    /// this renderer and go with it.
    snapshots: Snapshots<GlesRenderer>,
}

/// A connector driven by a CRTC.
struct Surface {
    output: Output,
    drm_output: GpuOutput,
    /// None when the planes' formats could not be described; clients then
    /// keep the global default feedback.
    feedback: Option<SurfaceFeedback>,
}

/// The dmabuf feedback sent to the surfaces shown on one output: `scanout`
/// to those the CRTC's planes show directly, so their clients allocate
/// buffers the planes accept; `render` to the others.
struct SurfaceFeedback {
    render: DmabufFeedback,
    scanout: DmabufFeedback,
}

impl Drm {
    /// Takes the seat, opens its primary GPU and lights every connected
    /// connector.
    pub fn new(hearth: &mut Hearth) -> anyhow::Result<Drm> {
        let (session, session_notifier) =
            LibSeatSession::new().context("cannot take the seat through libseat")?;
        let seat = session.seat();

        let primary_path = match udev::primary_gpu(&seat)? {
            Some(path) => path,
            None => udev::all_gpus(&seat)?
                .into_iter()
                .next()
                .with_context(|| format!("no GPU on {seat}"))?,
        };
        let primary_node = DrmNode::from_path(&primary_path)
            .with_context(|| format!("{} is not a DRM node", primary_path.display()))?;

        let mut libinput = Libinput::new_with_udev(LibinputSessionInterface::from(session.clone()));
        libinput
            .udev_assign_seat(&seat)
            .map_err(|()| anyhow::anyhow!("libinput cannot assign {seat}"))?;

        let mut drm = Drm {
            session,
            libinput: libinput.clone(),
            primary_node,
            gpu: None,
        };

        let udev = UdevBackend::new(&seat).context("cannot watch udev")?;
        for (device_id, path) in udev.device_list() {
            if device_id == primary_node.dev_id() {
                drm.gpu_added(hearth, path)?;
            }
        }
        let gpu = drm.gpu.as_ref().with_context(|| {
            format!(
                "the primary GPU {} is not on {seat}",
                primary_path.display()
            )
        })?;
        let connected = gpu
            .scanner
            .connectors()
            .values()
            .filter(|c| c.state() == connector::State::Connected)
            .count();
        anyhow::ensure!(
            connected == 0 || !gpu.surfaces.is_empty(),
            "none of the {connected} connected displays could be driven"
        );

        let loop_handle = hearth.loop_handle.clone();
        loop_handle
            .insert_source(udev, |event, _, state| {
                let State { hearth, backend } = state;
                if let Backend::Drm(drm) = backend {
                    drm.udev_event(hearth, event);
                }
            })
            .map_err(|e| e.error)?;
        loop_handle
            .insert_source(session_notifier, |event, _, state| {
                let State { hearth, backend } = state;
                if let Backend::Drm(drm) = backend {
                    drm.session_event(hearth, event);
                }
            })
            .map_err(|e| e.error)?;
        loop_handle
            .insert_source(LibinputInputBackend::new(libinput), |event, _, state| {
                if let InputEvent::Keyboard { event } = event {
                    keyboard_key(state, &event);
                }
            })
            .map_err(|e| e.error)?;

        Ok(drm)
    }

    pub fn is_active(&self) -> bool {
        self.session.is_active()
    }

    pub fn render(
        &mut self,
        hearth: &mut Hearth,
        output: &Output,
        frame: FrameId,
        layers: &[Layer],
        now: Instant,
    ) -> anyhow::Result<RenderOutcome> {
        if !self.is_active() {
            return Ok(RenderOutcome::Inactive);
        }
        let gpu = self.gpu.as_mut().context("no GPU")?;
        let surface = gpu
            .surfaces
            .values_mut()
            .find(|s| &s.output == output)
            .context("render requested for an unknown output")?;
        let elements = scene::output_elements(
            &mut gpu.renderer,
            hearth,
            output,
            layers,
            &gpu.snapshots,
            now,
        )?;

        let result = surface
            .drm_output
            .render_frame(&mut gpu.renderer, &elements, BG_BASE, FrameFlags::DEFAULT)
            .context("cannot render a frame")?;
        let is_empty = result.is_empty;
        if let Some(feedback) = &surface.feedback {
            send_feedback(hearth, output, layers, &result.states, feedback);
        }
        if is_empty {
            return Ok(RenderOutcome::NoDamage);
        }
        surface
            .drm_output
            .queue_frame(frame)
            .context("cannot queue a frame")?;
        Ok(RenderOutcome::Submitted)
    }

    pub fn snapshot(&mut self, id: ToplevelId, root: &WlSurface, origin: Point<i32, Logical>) {
        if let Some(gpu) = &mut self.gpu {
            gpu.snapshots.take(&mut gpu.renderer, id, root, origin);
        }
    }

    pub fn holds_snapshot(&self, id: ToplevelId) -> bool {
        self.gpu.as_ref().is_some_and(|gpu| gpu.snapshots.holds(id))
    }

    pub fn retain_snapshots(&mut self, wanted: impl Fn(ToplevelId) -> bool) {
        if let Some(gpu) = &mut self.gpu {
            gpu.snapshots.retain(wanted);
        }
    }

    /// Turns the CRTC of `output` off (DPMS off, planes disabled, pending
    /// frame dropped) or prepares it to be lit again: the next queued frame
    /// enables it, and its buffers are reset so that frame is drawn whole
    /// (unverified: level 3 exercises DPMS).
    pub fn set_output_power(&mut self, output: &Output, on: bool) -> anyhow::Result<()> {
        let gpu = self.gpu.as_mut().context("no GPU")?;
        let surface = gpu
            .surfaces
            .values_mut()
            .find(|s| &s.output == output)
            .context("unknown output")?;
        if on {
            surface.drm_output.reset_buffers();
            return Ok(());
        }
        if !self.session.is_active() {
            return Ok(());
        }
        surface
            .drm_output
            .with_compositor(|compositor| compositor.clear())
            .context("cannot turn the CRTC off")
    }

    pub fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        self.gpu
            .as_mut()
            .is_some_and(|gpu| gpu.renderer.import_dmabuf(dmabuf, None).is_ok())
    }

    fn udev_event(&mut self, hearth: &mut Hearth, event: UdevEvent) {
        match event {
            UdevEvent::Added { device_id, path } => {
                if device_id == self.primary_node.dev_id()
                    && self.gpu.is_none()
                    && let Err(error) = self.gpu_added(hearth, &path)
                {
                    tracing::error!("cannot open {}: {error:#}", path.display());
                }
            }
            UdevEvent::Changed { device_id } => {
                // While another session owns the display, connectors cannot
                // be lit; resuming rescans them.
                if device_id == self.primary_node.dev_id() && self.session.is_active() {
                    self.scan_connectors(hearth);
                }
            }
            UdevEvent::Removed { device_id } => {
                if device_id == self.primary_node.dev_id() {
                    self.gpu_removed(hearth);
                }
            }
        }
    }

    fn session_event(&mut self, hearth: &mut Hearth, event: SessionEvent) {
        match event {
            SessionEvent::PauseSession => {
                tracing::info!("session paused");
                self.libinput.suspend();
                if let Some(gpu) = &mut self.gpu {
                    gpu.outputs.pause();
                    for surface in gpu.surfaces.values() {
                        hearth.abandon_frame(&surface.output);
                    }
                }
            }
            SessionEvent::ActivateSession => {
                tracing::info!("session resumed");
                if self.libinput.resume().is_err() {
                    tracing::error!("libinput cannot resume: keyboards stay unavailable");
                }
                let Some(gpu) = &mut self.gpu else {
                    return;
                };
                if let Err(error) = gpu.outputs.activate(false) {
                    tracing::error!(%error, "cannot reactivate the GPU");
                }
                for surface in gpu.surfaces.values() {
                    surface.drm_output.reset_buffers();
                }
                gpu.keep_dark_outputs_off(hearth);
                self.scan_connectors(hearth);
                hearth.queue_redraw_all();
            }
        }
    }

    fn gpu_added(&mut self, hearth: &mut Hearth, path: &Path) -> anyhow::Result<()> {
        let fd = self
            .session
            .open(
                path,
                OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
            )
            .with_context(|| format!("cannot open {}", path.display()))?;
        let fd = DrmDeviceFd::new(DeviceFd::from(fd));
        let (device, notifier) =
            DrmDevice::new(fd.clone(), false).context("cannot initialize KMS")?;
        let gbm = GbmDevice::new(fd).context("cannot initialize GBM")?;
        let renderer = gles::renderer(&gbm)?;
        let render_formats = renderer.egl_context().dmabuf_render_formats().clone();

        let render_node = match self.primary_node.node_with_type(NodeType::Render) {
            Some(Ok(node)) => node,
            _ => self.primary_node,
        };
        let feedback = DmabufFeedbackBuilder::new(render_node.dev_id(), renderer.dmabuf_formats())
            .build()
            .context("cannot describe the dmabuf formats")?;
        let dmabuf_global = hearth
            .dmabuf_state
            .create_global_with_default_feedback::<State>(&hearth.display_handle, &feedback);

        let node = self.primary_node;
        let notifier = hearth
            .loop_handle
            .insert_source(notifier, move |event, _, state| {
                let State { hearth, backend } = state;
                let Backend::Drm(drm) = backend else {
                    return;
                };
                match event {
                    DrmEvent::VBlank(crtc) => drm.vblank(hearth, crtc),
                    DrmEvent::Error(error) => tracing::error!(%error, "KMS error"),
                }
            })
            .map_err(|e| e.error)?;

        let outputs = OutputManager::new(
            device,
            GbmAllocator::new(
                gbm.clone(),
                GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT,
            ),
            GbmFramebufferExporter::new(gbm.clone(), Some(node)),
            Some(gbm),
            COLOR_FORMATS,
            render_formats,
        );
        self.gpu = Some(Box::new(Gpu {
            outputs,
            renderer,
            render_node,
            scanner: DrmScanner::new(),
            surfaces: HashMap::new(),
            dmabuf_global,
            notifier,
            snapshots: Snapshots::default(),
        }));
        tracing::info!(device = %path.display(), "GPU opened");
        self.scan_connectors(hearth);
        Ok(())
    }

    fn gpu_removed(&mut self, hearth: &mut Hearth) {
        let Some(gpu) = self.gpu.take() else {
            return;
        };
        for surface in gpu.surfaces.values() {
            hearth.remove_output(&surface.output);
        }
        hearth
            .dmabuf_state
            .destroy_global::<State>(&hearth.display_handle, gpu.dmabuf_global);
        hearth.loop_handle.remove(gpu.notifier);
        tracing::info!("GPU removed");
    }

    /// Drops disconnected connectors and lights every connected one that has
    /// a CRTC but no output yet, which retries those that failed before.
    fn scan_connectors(&mut self, hearth: &mut Hearth) {
        let Some(gpu) = &mut self.gpu else {
            return;
        };
        let scan = match gpu.scanner.scan_connectors(gpu.outputs.device()) {
            Ok(scan) => scan,
            Err(error) => {
                tracing::error!(%error, "cannot scan connectors");
                return;
            }
        };
        for event in scan {
            match event {
                DrmScanEvent::Disconnected {
                    crtc: Some(crtc), ..
                } => {
                    if let Some(surface) = gpu.surfaces.remove(&crtc) {
                        hearth.remove_output(&surface.output);
                    }
                }
                DrmScanEvent::Connected {
                    connector,
                    crtc: None,
                } => {
                    tracing::warn!("no CRTC left for {}", connector_name(&connector));
                }
                DrmScanEvent::Connected { crtc: Some(_), .. }
                | DrmScanEvent::Disconnected { crtc: None, .. } => {}
            }
        }
        let mut unlit: Vec<(connector::Info, crtc::Handle)> = gpu
            .scanner
            .crtcs()
            .filter(|(_, crtc)| !gpu.surfaces.contains_key(crtc))
            .map(|(connector, crtc)| (connector.clone(), crtc))
            .collect();
        // The scanner lists connectors in no fixed order. Those found
        // together are lit in the kernel's, so that the outputs come in the
        // same order at every start.
        unlit.sort_by_key(|(connector, _)| u32::from(connector.handle()));
        for (connector, crtc) in unlit {
            if let Err(error) = gpu.connector_connected(hearth, &connector, crtc) {
                tracing::error!("cannot light {}: {error:#}", connector_name(&connector));
            }
        }
    }

    fn vblank(&mut self, hearth: &mut Hearth, crtc: crtc::Handle) {
        let Some(surface) = self
            .gpu
            .as_mut()
            .and_then(|gpu| gpu.surfaces.get_mut(&crtc))
        else {
            return;
        };
        match surface.drm_output.frame_submitted() {
            Ok(Some(frame)) => hearth.frame_done(&surface.output, frame, true),
            Ok(None) => tracing::debug!(
                output = surface.output.name(),
                "vertical blank of a frame queued by smithay"
            ),
            Err(error) => {
                if let Some(frame) = hearth.pending_frame(&surface.output) {
                    let error = anyhow::Error::new(error).context("the frame was not presented");
                    hearth.frame_failed(&surface.output, frame, &error);
                }
            }
        }
    }
}

impl Gpu {
    /// Feedback for the surfaces shown through `drm_output`: the scan-out
    /// tranche lists the formats both its planes and the renderer accept.
    fn surface_feedback(&self, drm_output: &GpuOutput) -> anyhow::Result<SurfaceFeedback> {
        let render_formats = self.renderer.dmabuf_formats();
        let (scanout_device, plane_formats) = drm_output.with_compositor(|compositor| {
            let surface = compositor.surface();
            let planes = surface.planes();
            let formats: FormatSet = planes
                .primary
                .iter()
                .chain(&planes.overlay)
                .flat_map(|plane| plane.formats.iter().copied())
                .filter(|format| render_formats.contains(format))
                .collect();
            (surface.device_fd().dev_id(), formats)
        });
        let scanout_device = scanout_device.context("cannot identify the KMS device")?;
        let main_device = self.render_node.dev_id();
        let builder = DmabufFeedbackBuilder::new(main_device, render_formats.clone());
        let render = builder
            .clone()
            .build()
            .context("cannot describe the render formats")?;
        let scanout = builder
            .add_preference_tranche(scanout_device, Some(TrancheFlags::Scanout), plane_formats)
            .build()
            .context("cannot describe the scan-out formats")?;
        Ok(SurfaceFeedback { render, scanout })
    }

    /// Clears the CRTC of every output that is off. Smithay commits a frame
    /// on every CRTC to fit a new one, an output that is off included, and
    /// a resumed session finds the display as the previous DRM master left
    /// it, so this runs after each of those.
    fn keep_dark_outputs_off(&self, hearth: &Hearth) {
        for surface in self.surfaces.values() {
            if hearth.output_is_on(&surface.output) {
                continue;
            }
            if let Err(error) = surface.drm_output.with_compositor(|c| c.clear()) {
                let output = surface.output.name();
                tracing::error!(output, %error, "cannot keep the output off");
            }
        }
    }

    fn connector_connected(
        &mut self,
        hearth: &mut Hearth,
        connector: &connector::Info,
        crtc: crtc::Handle,
    ) -> anyhow::Result<()> {
        let name = connector_name(connector);
        let drm_mode = connector
            .modes()
            .iter()
            .find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED))
            .or_else(|| connector.modes().first())
            .copied()
            .with_context(|| format!("{name} reports no mode"))?;
        let orientation = panel_orientation(self.outputs.device(), connector.handle())
            .unwrap_or_else(|error| {
                tracing::warn!("{name}: {error:#}; showing it upright");
                PanelOrientation::Normal
            });

        let (width_mm, height_mm) = connector.size().unwrap_or((0, 0));
        let output = Output::new(
            name.clone(),
            PhysicalProperties {
                size: (width_mm as i32, height_mm as i32).into(),
                subpixel: subpixel(connector.subpixel()),
                make: "Unknown".into(),
                model: "Unknown".into(),
            },
        );
        let mode = Mode::from(drm_mode);
        output.add_mode(mode);
        output.set_preferred(mode);
        output.change_current_state(
            Some(mode),
            Some(orientation.transform()),
            Some(Scale::Integer(1)),
            None,
        );

        // Smithay commits a first frame on the new CRTC, and, to fit it in
        // the bandwidth, may commit a frame over every CRTC. Each output
        // that is on gets the elements its next frame is built from, so such
        // a commit shows the picture it already shows, and the new CRTC gets
        // the standby fill. The others, which are off, are committed black.
        let now = Instant::now();
        let mut standby =
            DrmOutputRenderElements::<GlesRenderer, OutputRenderElements<GlesRenderer>>::new();
        for (&lit, surface) in &self.surfaces {
            if !hearth.output_is_on(&surface.output) {
                continue;
            }
            let layers = hearth.output_layers(&surface.output, now);
            let elements = scene::output_elements(
                &mut self.renderer,
                hearth,
                &surface.output,
                &layers,
                &self.snapshots,
                now,
            )?;
            standby.add_output(&lit, BG_BASE, elements);
        }
        standby.add_output(&crtc, BG_BASE, []);
        let drm_output = self
            .outputs
            .initialize_output::<_, OutputRenderElements<GlesRenderer>>(
                crtc,
                drm_mode,
                &[connector.handle()],
                &output,
                None,
                &mut self.renderer,
                &standby,
            );
        // Those commits drop the completions the lit outputs wait for, and
        // light the outputs that are off, black.
        for surface in self.surfaces.values() {
            hearth.abandon_frame(&surface.output);
            hearth.queue_redraw(&surface.output);
        }
        self.keep_dark_outputs_off(hearth);
        let drm_output = drm_output.with_context(|| format!("cannot drive {name}"))?;
        let feedback = self
            .surface_feedback(&drm_output)
            .inspect_err(|error| {
                tracing::warn!("{name}: {error:#}; no scan-out feedback");
            })
            .ok();
        tracing::info!(output = name, %orientation, "connector lit");
        self.surfaces.insert(
            crtc,
            Surface {
                output: output.clone(),
                drm_output,
                feedback,
            },
        );
        hearth.add_output(output);
        Ok(())
    }
}

/// Tells the clients shown on `output` which buffers to allocate, from
/// whether the last frame scanned their surfaces out.
fn send_feedback(
    hearth: &Hearth,
    output: &Output,
    layers: &[Layer],
    states: &RenderElementStates,
    feedback: &SurfaceFeedback,
) {
    for window in hearth.visible_windows(layers) {
        window.with_surfaces(|surface, data| {
            update_surface_primary_scanout_output(
                surface,
                output,
                data,
                states,
                default_primary_scanout_output_compare,
            );
        });
        window.send_dmabuf_feedback(output, surface_primary_scanout_output, |surface, _| {
            select_dmabuf_feedback(surface, states, &feedback.render, &feedback.scanout)
        });
    }
}

/// Super goes to the shell as Guide and system keys go to the shell; other
/// keys go to the focused client. Super is recognised before the keyboard
/// state takes the key, so that its modifier never reaches a client.
fn keyboard_key(state: &mut State, event: &impl KeyboardKeyEvent<LibinputInputBackend>) {
    let Some(keyboard) = state.hearth.seat.get_keyboard() else {
        return;
    };
    let keycode = event.key_code();
    let time_ms = Event::time_msec(event);
    let key_state = event.state();
    let pressed = key_state == KeyState::Pressed;
    let is_super = keyboard.with_xkb_state(state, |context| {
        let xkb = context.xkb().lock().unwrap_or_else(PoisonError::into_inner);
        input::is_super(xkb.raw_syms_for_key_in_layout(keycode, xkb.active_layout()))
    });
    if is_super {
        let guide = ShellInput::Action {
            action: UiAction::Guide,
            pressed,
            time_ms,
        };
        state.hearth.shell_input(guide, None);
        return;
    }
    let system_key = keyboard.input(
        state,
        keycode,
        key_state,
        SERIAL_COUNTER.next_serial(),
        time_ms,
        |_, _, keysym| match SystemKey::from_keysym(keysym.modified_sym()) {
            Some(key) => FilterResult::Intercept(key),
            None => FilterResult::Forward,
        },
    );
    if let Some(key) = system_key {
        let input = ShellInput::SystemKey {
            key,
            pressed,
            time_ms,
        };
        state.hearth.shell_input(input, None);
    }
}

/// The kernel's connector name, such as `eDP-1` or `HDMI-A-1`.
fn connector_name(connector: &connector::Info) -> String {
    format!(
        "{}-{}",
        connector.interface().as_str(),
        connector.interface_id()
    )
}

/// Reads the connector's `panel orientation` property. Connectors without
/// it, such as external displays, are upright.
fn panel_orientation(
    device: &DrmDevice,
    connector: connector::Handle,
) -> anyhow::Result<PanelOrientation> {
    let properties = device
        .get_properties(connector)
        .context("cannot read the connector properties")?;
    let (handles, values) = properties.as_props_and_values();
    for (&handle, &raw) in handles.iter().zip(values) {
        let info = device
            .get_property(handle)
            .context("cannot read a connector property")?;
        if info.name().to_bytes() != b"panel orientation" {
            continue;
        }
        let value_type = info.value_type();
        let value = value_type.convert_value(raw);
        let name = value
            .as_enum()
            .map(|e| e.name().to_string_lossy().into_owned())
            .with_context(|| format!("panel orientation has a non-enum value {raw}"))?;
        return PanelOrientation::from_drm_name(&name)
            .with_context(|| format!("unknown panel orientation `{name}`"));
    }
    Ok(PanelOrientation::Normal)
}

fn subpixel(subpixel: connector::SubPixel) -> Subpixel {
    match subpixel {
        connector::SubPixel::HorizontalRgb => Subpixel::HorizontalRgb,
        connector::SubPixel::HorizontalBgr => Subpixel::HorizontalBgr,
        connector::SubPixel::VerticalRgb => Subpixel::VerticalRgb,
        connector::SubPixel::VerticalBgr => Subpixel::VerticalBgr,
        connector::SubPixel::None => Subpixel::None,
        _ => Subpixel::Unknown,
    }
}
