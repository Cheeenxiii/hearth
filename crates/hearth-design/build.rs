//! Builds the `Hearth.Design` QML module, with the bridge that serves the
//! icons, the button glyphs and the avatars, and exports it to the crates that
//! depend on this one.
//!
//! Qt is found through qmake: `QMAKE`, or `qmake6` or `qmake` on `PATH`.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};

fn main() -> Result<(), Box<dyn Error>> {
    let module = QmlModule::new("Hearth.Design")
        .depend("QtQuick")
        .depend("QtQuick.Shapes")
        .qml_file(QmlFile::from("qml/Tokens.qml").singleton(true))
        .qml_file("qml/Metrics.qml")
        .qml_file("qml/PathShape.qml")
        .qml_file("qml/Icon.qml")
        .qml_file("qml/ButtonGlyph.qml");
    CxxQtBuilder::new_qml_module(module)
        // The crate has no C++ header. cxx-qt-build would watch the whole crate for
        // some, and writes `.qmlls.ini` there, so the second build would start over.
        .crate_include_root(None)
        .qt_module("Quick")
        .file("src/bridge.rs")
        .qrc_resources(pictures(Path::new("assets/avatars"))?)
        .build()
        .export();
    println!("cargo:rerun-if-changed=qml");
    println!("cargo:rerun-if-changed=assets");
    Ok(())
}

/// The PNG files of a directory, in a stable order.
fn pictures(directory: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    let mut pictures = Vec::new();
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.extension().is_some_and(|extension| extension == "png") {
            pictures.push(path);
        }
    }
    pictures.sort();
    Ok(pictures)
}
