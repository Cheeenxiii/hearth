//! Retained frames (ADR 0017): after the shell's client disconnects, each
//! output keeps showing the last frame of the toplevel that had the home
//! role there.
//!
//! The backend keeps a snapshot of every live home toplevel of the shell: the
//! textures of its whole surface tree, subsurfaces included, refreshed at
//! each commit. A snapshot is held by the textures themselves, so it does not
//! depend on the client's objects or on the order they are destroyed in.
//! When a home toplevel is destroyed while its client is gone, the core
//! promotes its snapshot to the retained frame of its output. The core holds
//! the frame's output and rectangle; a frame lives only while the backend
//! holds its snapshot.

use std::collections::HashMap;

use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, WaylandSurfaceTexture, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement};
use smithay::backend::renderer::utils::{CommitCounter, OpaqueRegions};
use smithay::backend::renderer::{Color32F, Frame, ImportAll, Renderer};
use smithay::output::Output;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Transform};

use crate::layout::{self, Role};
use crate::state::{Hearth, State};
use crate::windows::{ClientKind, Toplevel};

/// Identifies a toplevel across the core and the backend, which keys its
/// snapshot by it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ToplevelId(u64);

impl ToplevelId {
    /// The id that follows this one.
    pub fn next(self) -> ToplevelId {
        ToplevelId(self.0 + 1)
    }
}

/// A retained frame as the core holds it: the snapshot of a home toplevel,
/// where that toplevel was.
#[derive(Debug, Clone)]
pub struct RetainedFrame {
    pub toplevel: ToplevelId,
    /// Whether the toplevel had asked for that output, then its `mapping`:
    /// of two frames of one output, the higher was the one shown.
    pub rank: (bool, u64),
    pub output: Output,
    /// The toplevel's rectangle, relative to `output`.
    pub rect: Rectangle<i32, Logical>,
}

impl State {
    /// Refreshes the snapshot of the toplevel whose root surface is `root`
    /// when it is a mapped home toplevel of the shell. Runs after each
    /// commit of its surface tree.
    pub fn snapshot_home(&mut self, root: &WlSurface) {
        let Some(toplevel) = self
            .hearth
            .toplevels
            .iter()
            .find(|t| t.surface() == Some(root))
            .filter(|t| self.hearth.is_live_home(t))
        else {
            return;
        };
        let origin = Point::default() - toplevel.window.geometry().loc;
        self.backend.snapshot(toplevel.id, root, origin);
    }

    /// Runs as the xdg toplevel of `surface` is destroyed. When it is a home
    /// toplevel of the shell and its client is gone, its snapshot becomes
    /// the retained frame of its output.
    ///
    /// A client that destroys its toplevel is still connected, which leaves
    /// no frame; a disconnected client is already removed from the server
    /// when its objects are destroyed, which is what `Resource::client`
    /// reports whichever object is destroyed first.
    pub fn retain_frame_of_gone_client(&mut self, surface: &WlSurface) {
        if surface.client().is_some() {
            return;
        }
        let Some(toplevel) = self
            .hearth
            .toplevels
            .iter()
            .find(|t| t.surface() == Some(surface))
            .filter(|t| self.hearth.is_live_home(t))
        else {
            return;
        };
        if !self.backend.holds_snapshot(toplevel.id) {
            return;
        }
        let sizes = self.hearth.output_sizes();
        let outputs: Vec<Output> = self.hearth.layout_outputs().cloned().collect();
        let role = self.hearth.role(toplevel);
        let Some((output, placement)) = layout::place(&role, &sizes, false)
            .and_then(|p| outputs.get(p.output).map(|o| (o.clone(), p)))
        else {
            return;
        };
        let frame = RetainedFrame {
            toplevel: toplevel.id,
            rank: (role != Role::StrayHome, toplevel.mapping),
            output,
            rect: placement.rect,
        };
        if self
            .hearth
            .retained_frames
            .iter()
            .any(|f| f.output == frame.output && f.rank > frame.rank)
        {
            return;
        }
        tracing::info!(output = frame.output.name(), "home frame retained");
        self.hearth
            .retained_frames
            .retain(|f| f.output != frame.output);
        self.hearth.retained_frames.push(frame);
    }
}

impl Hearth {
    /// Whether `toplevel` is a mapped home toplevel of the shell, whose last
    /// frame outlives it when its client disconnects: its client holds the
    /// bound `hearth_shell_v1` object, or is already disconnected, which
    /// destroys the client's objects in no fixed order.
    pub fn is_live_home(&self, toplevel: &Toplevel) -> bool {
        toplevel.kind == ClientKind::Shell
            && toplevel.mapped
            && matches!(self.role(toplevel), Role::Home { .. } | Role::StrayHome)
            && (!toplevel.client_connected() || self.shell_serves(toplevel))
    }

    /// Whether the bound `hearth_shell_v1` object belongs to the client of
    /// `toplevel`.
    fn shell_serves(&self, toplevel: &Toplevel) -> bool {
        self.shell
            .as_ref()
            .zip(toplevel.surface())
            .is_some_and(|(shell, surface)| shell.id().same_client_as(&surface.id()))
    }

    /// The retained frames as the layout sees them.
    pub fn retained_entries(&self) -> Vec<layout::Retained> {
        self.retained_frames
            .iter()
            .filter_map(|f| {
                let output = self.layout_outputs().position(|o| *o == f.output)?;
                Some(layout::Retained {
                    toplevel: f.toplevel,
                    output,
                    rect: f.rect,
                })
            })
            .collect()
    }

    /// The outputs that hold a retained frame.
    pub fn retained_outputs(&self) -> impl Iterator<Item = &Output> {
        self.retained_frames.iter().map(|f| &f.output)
    }

    /// Whether `output` holds a retained frame.
    pub fn holds_retained_frame(&self, output: &Output) -> bool {
        self.retained_outputs().any(|o| o == output)
    }

    /// Ends the retained frames that a mapped home toplevel of a connected
    /// client now covers on the same output, once it has faded in.
    pub fn end_replaced_retained_frames(&mut self) {
        if self.retained_frames.is_empty() || !self.shell_bound() {
            return;
        }
        let outputs: Vec<Output> = self.layout_outputs().cloned().collect();
        let shown: Vec<Output> = self
            .toplevels
            .iter()
            .filter(|t| t.mapped && !t.is_fading_in() && t.client_connected())
            .filter_map(|t| match self.role(t) {
                Role::Home { output } => outputs.get(output).cloned(),
                Role::StrayHome => outputs.first().cloned(),
                Role::Overlay | Role::Notice | Role::Game { .. } | Role::Hidden => None,
            })
            .collect();
        self.retained_frames.retain(|frame| {
            let replaced = shown.contains(&frame.output);
            if replaced {
                tracing::info!(output = frame.output.name(), "retained frame replaced");
            }
            !replaced
        });
    }

    /// Ends the retained frame of a disconnected output.
    pub fn end_retained_frame_on(&mut self, output: &Output) {
        self.retained_frames.retain(|f| f.output != *output);
    }

    /// Ends the retained frames whose snapshot `held` denies: the backend
    /// lost it with its renderer.
    pub fn retain_frames_held(&mut self, held: impl Fn(ToplevelId) -> bool) {
        self.retained_frames.retain(|f| held(f.toplevel));
    }

    /// Whether the backend must keep the snapshot of toplevel `id`: it is a
    /// live home toplevel of the shell, or its frame is retained.
    pub fn wants_snapshot(&self, id: ToplevelId) -> bool {
        self.retained_frames.iter().any(|f| f.toplevel == id)
            || self
                .toplevels
                .iter()
                .any(|t| t.id == id && self.is_live_home(t))
    }
}

/// The snapshots of the home toplevels, for one renderer.
pub struct Snapshots<R: Renderer> {
    frames: HashMap<ToplevelId, Vec<SnapshotSurface<R::TextureId>>>,
}

/// One surface of a snapshot's surface tree, in the frame's space.
struct SnapshotSurface<T> {
    id: Id,
    content: SnapshotContent<T>,
    rect: Rectangle<i32, Logical>,
    src: Rectangle<f64, Buffer>,
    transform: Transform,
    /// Opaque regions, relative to `rect`.
    opaque: Vec<Rectangle<i32, Logical>>,
}

#[derive(Debug, Clone)]
enum SnapshotContent<T> {
    Texture(T),
    Solid(Color32F),
}

impl<R: Renderer> Default for Snapshots<R> {
    fn default() -> Self {
        Snapshots {
            frames: HashMap::new(),
        }
    }
}

impl<R> Snapshots<R>
where
    R: Renderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    /// Replaces the snapshot of toplevel `id` with the textures `renderer`
    /// holds for the surface tree of `root`, importing the buffers it has
    /// not drawn yet. `origin` is where the root surface sits in the frame.
    /// A tree that shows nothing has no snapshot.
    pub fn take(
        &mut self,
        renderer: &mut R,
        id: ToplevelId,
        root: &WlSurface,
        origin: Point<i32, Logical>,
    ) {
        let elements = render_elements_from_surface_tree::<R, WaylandSurfaceRenderElement<R>>(
            renderer,
            root,
            origin.to_physical(1),
            1.0,
            1.0,
            Kind::Unspecified,
        );
        let surfaces: Vec<SnapshotSurface<R::TextureId>> =
            elements.iter().map(SnapshotSurface::from_element).collect();
        if surfaces.is_empty() {
            self.frames.remove(&id);
        } else {
            self.frames.insert(id, surfaces);
        }
    }
}

impl<R: Renderer> Snapshots<R> {
    pub fn holds(&self, id: ToplevelId) -> bool {
        self.frames.contains_key(&id)
    }

    /// Drops the snapshot of every toplevel for which `wanted` is false.
    pub fn retain(&mut self, wanted: impl Fn(ToplevelId) -> bool) {
        self.frames.retain(|&id, _| wanted(id));
    }

    /// The elements of the snapshot of toplevel `id` drawn at `location` of
    /// the output with `alpha` as opacity, topmost first.
    pub fn elements(
        &self,
        id: ToplevelId,
        location: Point<i32, Logical>,
        alpha: f32,
    ) -> impl Iterator<Item = RetainedElement<R>> + '_
    where
        R::TextureId: Clone,
    {
        self.frames
            .get(&id)
            .into_iter()
            .flatten()
            .map(move |surface| RetainedElement {
                id: surface.id.clone(),
                content: surface.content.clone(),
                geometry: Rectangle::new(surface.rect.loc + location, surface.rect.size),
                src: surface.src,
                transform: surface.transform,
                opaque: surface.opaque.clone(),
                alpha,
            })
    }
}

impl<T: Clone> SnapshotSurface<T> {
    /// What `element` draws, at output scale 1, as the scene draws it.
    fn from_element<R>(element: &WaylandSurfaceRenderElement<R>) -> SnapshotSurface<T>
    where
        R: Renderer<TextureId = T> + ImportAll,
    {
        let scale = Scale::from(1.0);
        let geometry = element.geometry(scale);
        let content = match element.texture() {
            WaylandSurfaceTexture::Texture(texture) => SnapshotContent::Texture(texture.clone()),
            WaylandSurfaceTexture::SolidColor(color) => SnapshotContent::Solid(*color),
        };
        SnapshotSurface {
            id: Id::new(),
            content,
            rect: Rectangle::new(geometry.loc.to_logical(1), geometry.size.to_logical(1)),
            src: element.src(),
            transform: element.transform(),
            opaque: element
                .opaque_regions(scale)
                .iter()
                .map(|r| Rectangle::new(r.loc.to_logical(1), r.size.to_logical(1)))
                .collect(),
        }
    }
}

/// One surface of a retained frame, as drawn on an output.
pub struct RetainedElement<R: Renderer> {
    id: Id,
    content: SnapshotContent<R::TextureId>,
    geometry: Rectangle<i32, Logical>,
    src: Rectangle<f64, Buffer>,
    transform: Transform,
    opaque: Vec<Rectangle<i32, Logical>>,
    alpha: f32,
}

impl<R: Renderer> Element for RetainedElement<R> {
    fn id(&self) -> &Id {
        &self.id
    }

    /// A retained frame never changes.
    fn current_commit(&self) -> CommitCounter {
        CommitCounter::default()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.src
    }

    fn transform(&self) -> Transform {
        self.transform
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry.to_physical_precise_round(scale)
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        if self.alpha < 1.0 {
            return OpaqueRegions::default();
        }
        self.opaque
            .iter()
            .map(|r| r.to_physical_precise_round(scale))
            .collect()
    }

    fn alpha(&self) -> f32 {
        self.alpha
    }
}

impl<R: Renderer> RenderElement<R> for RetainedElement<R> {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), R::Error> {
        match &self.content {
            SnapshotContent::Texture(texture) => frame.render_texture_from_to(
                texture,
                src,
                dst,
                damage,
                opaque_regions,
                self.transform,
                self.alpha,
            ),
            SnapshotContent::Solid(color) => frame.draw_solid(dst, damage, *color * self.alpha),
        }
    }
}
