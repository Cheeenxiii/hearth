//! What an output shows: the layers of the layout above the compositor's
//! own image, under the black layer of the output's level.
//!
//! The compositor's image is one solid fill of the design system's `bgBase`
//! colour (ADR 0015), so it parses no content and cannot fail. It is the
//! first frame of every output and stays underneath clients, which is what a
//! panel shows whenever no client covers it.

use std::time::Instant;

use anyhow::Context;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::render_elements;
use smithay::backend::renderer::element::solid::{SolidColorBuffer, SolidColorRenderElement};
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::utils::RescaleRenderElement;
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::{Color32F, ImportAll, ImportMem, Renderer};
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Physical, Point, Size};

use crate::layout::{Cursor, Layer};
use crate::retained::{RetainedElement, Snapshots};
use crate::state::Hearth;
use crate::windows::ClientKind;

/// Colour of the dimming layer; its opacity comes from the layout.
const DIM: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);

/// The design system's `bgBase` (`#101113`): the compositor's image.
pub const BG_BASE: Color32F = Color32F::new(16.0 / 255.0, 17.0 / 255.0, 19.0 / 255.0, 1.0);

render_elements! {
    pub OutputRenderElements<R> where R: ImportAll + ImportMem;
    Window = RescaleRenderElement<WaylandSurfaceRenderElement<R>>,
    Retained = RetainedElement<R>,
    Solid = SolidColorRenderElement,
}

/// The compositor's own drawing for one output, in the output's logical
/// space: its image, the dimming layer and the black layer of its level.
///
/// The buffers keep their identity across frames, so an unchanged image
/// produces no damage.
#[derive(Debug)]
pub struct CompositorImage {
    fill: SolidColorBuffer,
    dim: SolidColorBuffer,
    level: SolidColorBuffer,
}

impl CompositorImage {
    pub fn new(size: Size<i32, Logical>) -> CompositorImage {
        CompositorImage {
            fill: SolidColorBuffer::new(size, BG_BASE),
            dim: SolidColorBuffer::new(size, DIM),
            level: SolidColorBuffer::new(size, DIM),
        }
    }

    fn dim(&self, alpha: f32) -> SolidColorRenderElement {
        SolidColorRenderElement::from_buffer(&self.dim, (0, 0), 1.0, alpha, Kind::Unspecified)
    }

    /// Black over everything, showing the picture at `level`.
    fn level(&self, level: f32) -> SolidColorRenderElement {
        SolidColorRenderElement::from_buffer(
            &self.level,
            (0, 0),
            1.0,
            1.0 - level,
            Kind::Unspecified,
        )
    }

    fn fill(&self) -> SolidColorRenderElement {
        SolidColorRenderElement::from_buffer(&self.fill, (0, 0), 1.0, 1.0, Kind::Unspecified)
    }
}

/// Elements for `output`, topmost first: the black layer of the output's
/// level below 1, the layout's layers, then the compositor's image.
/// `snapshots` holds the textures of the retained frames the layers name.
///
/// Outputs are never scaled: one logical pixel is one physical pixel. A
/// toplevel is scaled only while its last frame is not of the size of its
/// place, as after a change of output or for a game window that chose its own
/// size. A game is on black wherever it does not cover its place.
pub fn output_elements<R>(
    renderer: &mut R,
    hearth: &Hearth,
    output: &Output,
    layers: &[Layer],
    snapshots: &Snapshots<R>,
    now: Instant,
) -> anyhow::Result<Vec<OutputRenderElements<R>>>
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Clone + 'static,
{
    let image = hearth
        .compositor_image(output)
        .context("output has no compositor image")?;
    let mut elements = Vec::new();
    let level = hearth.output_level(output, now);
    if level < 1.0 {
        elements.push(OutputRenderElements::Solid(image.level(level)));
    }
    for layer in layers.iter().rev() {
        match layer {
            Layer::Window {
                window,
                rect,
                alpha,
            } => {
                let Some(toplevel) = hearth.toplevels.get(*window) else {
                    continue;
                };
                let geometry = toplevel.window.geometry();
                let fit = hearth.fit(*window, *rect);
                let origin = fit.origin.to_physical(1);
                for (tree, at) in toplevel.trees() {
                    let at = origin + (at - geometry.loc).to_physical(1);
                    elements.extend(tree_elements(
                        renderer, &tree, at, origin, fit.scale, *alpha,
                    ));
                }
                if matches!(toplevel.kind, ClientKind::Game { .. })
                    && hearth.dialog_of(*window).is_none()
                    && !(geometry.size == rect.size && toplevel.is_opaque())
                {
                    elements.push(OutputRenderElements::Solid(SolidColorRenderElement::new(
                        toplevel.backdrop.clone(),
                        rect.to_physical(1),
                        CommitCounter::default(),
                        Color32F::BLACK * *alpha,
                        Kind::Unspecified,
                    )));
                }
            }
            Layer::Retained {
                toplevel,
                rect,
                alpha,
            } => elements.extend(
                snapshots
                    .elements(*toplevel, rect.loc, *alpha)
                    .map(OutputRenderElements::Retained),
            ),
            Layer::Dim { alpha } => elements.push(OutputRenderElements::Solid(image.dim(*alpha))),
            Layer::Cursor(Cursor {
                surface,
                origin,
                scale,
            }) => {
                let origin = origin.to_physical(1);
                elements.extend(tree_elements(
                    renderer, surface, origin, origin, *scale, 1.0,
                ));
            }
        }
    }
    elements.push(OutputRenderElements::Solid(image.fill()));
    Ok(elements)
}

/// The surfaces of the tree of `root`, topmost first, with its corner at `at`,
/// then scaled from `origin`.
fn tree_elements<R>(
    renderer: &mut R,
    root: &WlSurface,
    at: Point<i32, Physical>,
    origin: Point<i32, Physical>,
    scale: f64,
    alpha: f32,
) -> impl Iterator<Item = OutputRenderElements<R>> + use<R>
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Clone + 'static,
{
    render_elements_from_surface_tree::<R, WaylandSurfaceRenderElement<R>>(
        renderer,
        root,
        at,
        1.0,
        alpha,
        Kind::Unspecified,
    )
    .into_iter()
    .map(move |element| RescaleRenderElement::from_element(element, origin, scale))
    .map(OutputRenderElements::Window)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The design tokens the shell draws with.
    const TOKENS: &str = include_str!("../../hearth-design/qml/Tokens.qml");

    #[test]
    fn the_compositor_image_is_the_design_systems_bg_base() {
        let channel = |value: f32| (value * 255.0).round() as u8;
        let token = format!(
            "readonly property color bgBase: \"#{:02x}{:02x}{:02x}\"",
            channel(BG_BASE.r()),
            channel(BG_BASE.g()),
            channel(BG_BASE.b())
        );
        assert!(
            TOKENS.lines().any(|line| line.trim() == token),
            "Tokens.qml has no line `{token}`"
        );
        assert_eq!(BG_BASE.a(), 1.0);
    }
}
