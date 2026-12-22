//! The QML singletons that serve the vendored art, `Icons` and `Glyphs` the
//! path data of the icons (`crate::icons`) and button glyphs
//! (`crate::glyphs`), `Avatars` the players' pictures (`crate::avatars`), and
//! the crate's only unsafe code besides `init`.

#![allow(unsafe_code)]

#[cxx_qt::bridge]
pub mod ffi {
    // SAFETY: types from cxx-qt-lib, declared with the headers that define
    // them.
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
        include!("cxx-qt-lib/qurl.h");
        type QUrl = cxx_qt_lib::QUrl;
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

    // SAFETY: the declarations below are generated into C++ by cxx-qt and
    // implemented in Rust in this file.
    #[auto_cxx_name]
    #[namespace = "hearth"]
    unsafe extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(QStringList, names, READ = names, CONSTANT)]
        type Avatars = super::AvatarsRust;

        /// The pictures a player chooses from, in the order they show.
        fn names(self: &Avatars) -> QStringList;

        /// The file of the picture; empty for a name that is not in the set.
        #[qinvokable]
        fn source(self: &Avatars, name: &QString) -> QUrl;
    }
}

use cxx_qt_lib::{QString, QStringList, QUrl};

use crate::{avatars, glyphs, icons};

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
pub struct AvatarsRust;

impl ffi::Avatars {
    fn names(&self) -> QStringList {
        let mut names = QStringList::default();
        for name in avatars::NAMES {
            names.append(QString::from(name));
        }
        names
    }

    fn source(&self, name: &QString) -> QUrl {
        avatars::resource(&name.to_string())
            .map(|resource| QUrl::from(&QString::from(&resource)))
            .unwrap_or_default()
    }
}
