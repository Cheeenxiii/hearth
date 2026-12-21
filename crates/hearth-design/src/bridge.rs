//! `Icons`, the QML singleton that serves the vendored icons' path data
//! (`crate::icons`), and the crate's only unsafe code besides `init`.

#![allow(unsafe_code)]

#[cxx_qt::bridge]
pub mod ffi {
    // SAFETY: a type from cxx-qt-lib, declared with the header that defines
    // it.
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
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

        /// The width and height of every icon's view box, whose top is at
        /// minus this value.
        fn view_box_size(self: &Icons) -> i32;

        /// The SVG path data of a Material Symbols icon; empty for an icon
        /// that is not vendored.
        #[qinvokable]
        fn path(self: &Icons, name: &QString) -> QString;
    }
}

use cxx_qt_lib::QString;

use crate::icons;

#[derive(Default)]
pub struct IconsRust;

impl ffi::Icons {
    fn view_box_size(&self) -> i32 {
        icons::VIEW_BOX[2]
    }

    fn path(&self, name: &QString) -> QString {
        icons::path(&name.to_string())
            .map(QString::from)
            .unwrap_or_default()
    }
}
