//! The QML singleton `Panels`: how high the panel of a machine really is.

#![allow(unsafe_code)]

#[cxx_qt::bridge]
mod ffi {
    // SAFETY: types from cxx-qt-lib, declared with the headers that define
    // them, and a function of this crate that only reads the screens of Qt.
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;

        include!("panels.h");
        #[namespace = "hearth"]
        #[cxx_name = "shorterSide"]
        fn shorter_side(name: &QString) -> f64;
    }

    // SAFETY: the declarations below are generated into C++ by cxx-qt and
    // implemented in Rust in this file.
    #[auto_cxx_name]
    #[namespace = "hearth"]
    unsafe extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        type Panels = super::PanelsRust;

        /// The height in millimetres of the screen called `name`, when it is one of
        /// `built_in`, the panels of the machine; 0 for any other: a television
        /// often gives a size that is not its own, and is not held in the hands.
        #[qinvokable]
        fn height(self: &Panels, name: &QString, built_in: &QStringList) -> f64;
    }
}

use cxx_qt_lib::{CaseSensitivity, QString, QStringList};

#[derive(Default)]
pub struct PanelsRust;

impl ffi::Panels {
    fn height(&self, name: &QString, built_in: &QStringList) -> f64 {
        if built_in.contains(name, CaseSensitivity::CaseSensitive) {
            ffi::shorter_side(name)
        } else {
            0.0
        }
    }
}
