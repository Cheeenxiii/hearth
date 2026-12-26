//! The QML singletons that serve the vendored art, `Icons`, `Glyphs` and
//! `Logo` the path data of the icons (`crate::icons`), the button glyphs
//! (`crate::glyphs`) and the logo (`crate::logo`), the enums of a controller,
//! `Controller`. The crate's unsafe code is here, in `crate::text_entry_bridge` and in
//! `init`.

#![allow(unsafe_code)]

#[cxx_qt::bridge]
pub mod ffi {
    // SAFETY: types from cxx-qt-lib, declared with the headers that define
    // them.
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    // Reached in QML as `Controller.<value>`; value names are unique across the
    // enums.
    #[qml_element]
    qnamespace!("hearth::Controller");

    /// A button of the player's controller, by its place.
    #[qenum]
    #[namespace = "hearth::Controller"]
    enum ControllerButton {
        BottomButton,
        RightButton,
        TopButton,
        LeftButton,
        L1Button,
        R1Button,
        L2Button,
        R2Button,
        L3Button,
        R3Button,
        SelectButton,
        StartButton,
        DpadUpButton,
        DpadDownButton,
        DpadLeftButton,
        DpadRightButton,
        HomeButton,
    }

    /// The labels printed on the face buttons of a controller; `Position` when
    /// they are unknown, and `Remote` for the remote of a television, which
    /// the hints draw no button of. The shell asserts that the others match
    /// `hearth_shell_v1.button_labels`.
    #[qenum]
    #[namespace = "hearth::Controller"]
    enum ButtonLabels {
        Position,
        Xbox,
        PlayStation,
        Nintendo,
        Remote,
    }

    /// The direction of a move that reached an edge; `InPlace` for a press
    /// with nothing to do.
    #[qenum]
    #[namespace = "hearth::Controller"]
    enum Direction {
        Up,
        Down,
        Left,
        Right,
        InPlace,
    }

    // SAFETY: the declarations below are generated into C++ by cxx-qt and
    // implemented in Rust in this file.
    #[auto_cxx_name]
    #[namespace = "hearth"]
    unsafe extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(i32, view_box_size, READ = view_box_size, CONSTANT)]
        type Icons = super::IconsRust;

        /// The width and height of every icon's view box.
        fn view_box_size(self: &Icons) -> i32;

        /// The SVG path data of a Phosphor icon; empty for an icon
        /// that is not vendored.
        #[qinvokable]
        fn path(self: &Icons, name: &QString) -> QString;

        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(i32, margin, READ = margin, CONSTANT)]
        #[qproperty(i32, drawing_size, READ = drawing_size, CONSTANT)]
        type Glyphs = super::GlyphsRust;

        /// The margin around every glyph's drawing.
        fn margin(self: &Glyphs) -> i32;

        /// The width and height of every glyph's drawing.
        fn drawing_size(self: &Glyphs) -> i32;

        /// The SVG path data of a Kenney glyph; empty for a glyph that is
        /// not vendored.
        #[qinvokable]
        #[cxx_name = "path"]
        fn glyph_path(self: &Glyphs, name: &QString) -> QString;

        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(f64, height, READ = height, CONSTANT)]
        #[qproperty(QString, flame_color, READ = flame_color, CONSTANT)]
        type Logo = super::LogoRust;

        /// The height of the H in the units of the drawing.
        fn height(self: &Logo) -> f64;

        /// The colour of the flame.
        fn flame_color(self: &Logo) -> QString;

        /// The width of the name for an H of `pixels`, in the units of the drawing.
        #[qinvokable]
        fn width(self: &Logo, pixels: f64) -> f64;

        /// Where the middle of its arch is, in the same units.
        #[qinvokable]
        fn middle(self: &Logo, pixels: f64) -> f64;

        /// The SVG path data of a part of the logo for an H of `pixels`.
        #[qinvokable]
        #[cxx_name = "path"]
        fn logo_path(self: &Logo, pixels: f64, part: &QString) -> QString;

        /// That of its flame as it stands (`crate::logo::Flame`).
        #[qinvokable]
        fn flame(self: &Logo, pixels: f64, low: f64, life: f64, time: f64) -> QString;
    }
}

pub use ffi::{ButtonLabels, ControllerButton, Direction};

use cxx_qt_lib::QString;

use crate::{glyphs, icons, logo};

#[derive(Default)]
pub struct IconsRust;

impl ffi::Icons {
    fn view_box_size(&self) -> i32 {
        icons::VIEW_BOX_SIZE
    }

    fn path(&self, name: &QString) -> QString {
        icons::path(&name.to_string())
            .map(QString::from)
            .unwrap_or_default()
    }
}

#[derive(Default)]
pub struct GlyphsRust;

impl ffi::Glyphs {
    fn margin(&self) -> i32 {
        glyphs::MARGIN
    }

    fn drawing_size(&self) -> i32 {
        glyphs::DRAWING_SIZE
    }

    fn glyph_path(&self, name: &QString) -> QString {
        glyphs::path(&name.to_string())
            .map(QString::from)
            .unwrap_or_default()
    }
}

#[derive(Default)]
pub struct LogoRust;

impl ffi::Logo {
    fn height(&self) -> f64 {
        logo::HEIGHT
    }

    fn flame_color(&self) -> QString {
        logo::flame_color().map(QString::from).unwrap_or_default()
    }

    fn width(&self, pixels: f64) -> f64 {
        logo::width(logo::Size::of(pixels)).unwrap_or_default()
    }

    fn middle(&self, pixels: f64) -> f64 {
        logo::middle(logo::Size::of(pixels)).unwrap_or_default()
    }

    fn logo_path(&self, pixels: f64, part: &QString) -> QString {
        logo::path(logo::Size::of(pixels), &part.to_string())
            .map(QString::from)
            .unwrap_or_default()
    }

    fn flame(&self, pixels: f64, low: f64, life: f64, time: f64) -> QString {
        logo::flame(logo::Size::of(pixels), logo::Flame { low, life, time })
            .map(QString::from)
            .unwrap_or_default()
    }
}
