//! The QML singletons that serve the vendored art, `Icons` and `Glyphs` the
//! path data of the icons (`crate::icons`) and button glyphs
//! (`crate::glyphs`), the enums of a controller, `Controller`. The crate's
//! unsafe code is here, in `crate::text_entry_bridge` and in `init`.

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
    }
}

pub use ffi::{ButtonLabels, ControllerButton, Direction};

use std::fmt;

use cxx_qt_lib::QString;

use crate::{glyphs, icons};

// By number: cxx-qt derives nothing for its enums.
impl fmt::Debug for ControllerButton {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "ControllerButton({})", self.repr)
    }
}

impl fmt::Debug for Direction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Direction({})", self.repr)
    }
}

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
