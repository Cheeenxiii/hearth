//! What an output shows: client windows above the compositor's own image.
//!
//! The compositor's image is drawn from solid fills only, so it parses no
//! content and cannot fail. It is the first frame of every output and stays
//! underneath clients, which is what a panel shows whenever no client covers
//! it.

use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::solid::{SolidColorBuffer, SolidColorRenderElement};
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::element::{AsRenderElements, render_elements};
use smithay::backend::renderer::{Color32F, ImportAll, ImportMem, Renderer};
use smithay::desktop::{Space, Window};
use smithay::output::Output;
use smithay::utils::{Logical, Point, Rectangle, Size};

/// Background of every output.
pub const BACKDROP: Color32F = Color32F::new(0.063, 0.078, 0.094, 1.0);
/// The ember mark drawn in the lower third of the compositor's image.
pub const EMBER: Color32F = Color32F::new(0.910, 0.635, 0.227, 1.0);

render_elements! {
    pub OutputRenderElements<R> where R: ImportAll + ImportMem;
    Window = WaylandSurfaceRenderElement<R>,
    Solid = SolidColorRenderElement,
}

/// The compositor's own image for one output, in the output's logical space.
///
/// The buffers keep their identity across frames, so an unchanged image
/// produces no damage.
#[derive(Debug)]
pub struct CompositorImage {
    backdrop: SolidColorBuffer,
    ember: SolidColorBuffer,
    ember_location: Point<i32, Logical>,
}

impl CompositorImage {
    pub fn new(size: Size<i32, Logical>) -> CompositorImage {
        let ember = ember_geometry(size);
        CompositorImage {
            backdrop: SolidColorBuffer::new(size, BACKDROP),
            ember: SolidColorBuffer::new(ember.size, EMBER),
            ember_location: ember.loc,
        }
    }

    fn elements(&self) -> [SolidColorRenderElement; 2] {
        let element = |buffer: &SolidColorBuffer, location: Point<i32, Logical>| {
            SolidColorRenderElement::from_buffer(
                buffer,
                location.to_physical(1),
                1.0,
                1.0,
                Kind::Unspecified,
            )
        };
        [
            element(&self.ember, self.ember_location),
            element(&self.backdrop, Point::default()),
        ]
    }
}

/// The ember mark: a fifth of the width, centred, three quarters down.
///
/// The mark is deliberately off-centre vertically, so a capture tells every
/// panel orientation apart.
pub fn ember_geometry(size: Size<i32, Logical>) -> Rectangle<i32, Logical> {
    let width = (size.w / 5).max(1);
    let height = (size.h / 60).max(2);
    let x = (size.w - width) / 2;
    let y = size.h * 3 / 4 - height / 2;
    Rectangle::new((x, y).into(), (width, height).into())
}

/// Elements for `output`, topmost first: windows, then the compositor's image.
///
/// Outputs are never scaled: one logical pixel is one physical pixel.
pub fn output_elements<R>(
    renderer: &mut R,
    space: &Space<Window>,
    output: &Output,
    image: &CompositorImage,
) -> Vec<OutputRenderElements<R>>
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Clone + 'static,
{
    let mut elements = Vec::new();
    if let Some(output_geometry) = space.output_geometry(output) {
        for window in space.elements_for_output(output).rev() {
            let Some(location) = space.element_location(window) else {
                continue;
            };
            let origin = (location - window.geometry().loc - output_geometry.loc).to_physical(1);
            elements.extend(
                AsRenderElements::<R>::render_elements::<WaylandSurfaceRenderElement<R>>(
                    window,
                    renderer,
                    origin,
                    1.0.into(),
                    1.0,
                )
                .into_iter()
                .map(OutputRenderElements::Window),
            );
        }
    }
    elements.extend(
        image
            .elements()
            .into_iter()
            .map(OutputRenderElements::Solid),
    );
    elements
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ember_sits_centred_in_the_lower_third() {
        for (w, h) in [(1280, 800), (1920, 1080), (1280, 720), (640, 480)] {
            let size = Size::from((w, h));
            let ember = ember_geometry(size);
            assert!(Rectangle::from_size(size).contains_rect(ember), "{w}x{h}");
            assert_eq!(ember.loc.x * 2 + ember.size.w, w - (w - ember.size.w) % 2);
            assert!(ember.loc.y > h * 2 / 3, "{w}x{h}");
        }
    }

    #[test]
    fn ember_survives_tiny_outputs() {
        let ember = ember_geometry(Size::from((1, 1)));
        assert!(!ember.is_empty());
    }
}
