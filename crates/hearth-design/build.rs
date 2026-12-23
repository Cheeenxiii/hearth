//! Builds the `Hearth.Design` QML module, with the bridge of `Icons`,
//! `Glyphs` and `Controller`, and exports it to the crates that depend on this one.
//!
//! Qt is found through qmake: `QMAKE`, or `qmake6` or `qmake` on `PATH`.

use std::env;
use std::error::Error;
use std::io::ErrorKind;
use std::path::PathBuf;

use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};

fn main() -> Result<(), Box<dyn Error>> {
    forget_types_of_last_build()?;
    let module = QmlModule::new("Hearth.Design")
        .depend("QtQuick")
        .depend("QtQuick.Shapes")
        .qml_file(QmlFile::from("qml/Tokens.qml").singleton(true))
        .qml_file(QmlFile::from("qml/Motion.qml").singleton(true))
        .qml_file(QmlFile::from("qml/ControllerGlyphs.qml").singleton(true))
        .qml_file("qml/Metrics.qml")
        .qml_file("qml/PathShape.qml")
        .qml_file("qml/Icon.qml")
        .qml_file("qml/ButtonGlyph.qml")
        .qml_file("qml/Wordmark.qml")
        .qml_file("qml/UiText.qml")
        .qml_file("qml/CrossFade.qml")
        .qml_file("qml/RowList.qml")
        .qml_file("qml/ControllerGlyph.qml")
        .qml_file("qml/HintBar.qml");
    CxxQtBuilder::new_qml_module(module)
        // The crate has no C++ header. cxx-qt-build would watch the whole crate for
        // some, and writes `.qmlls.ini` there, so the second build would start over.
        .crate_include_root(None)
        .qt_module("Quick")
        .file("src/bridge.rs")
        .build()
        .export();
    println!("cargo:rerun-if-changed=qml");
    println!("cargo:rerun-if-changed=assets");
    Ok(())
}

/// Removes the description of the module's types that the last build left:
/// cxx-qt-build 0.10 compiles the QML before it writes this file, so a later
/// build would give other code than a first one. The build script of
/// hearth-shell does the same.
fn forget_types_of_last_build() -> Result<(), Box<dyn Error>> {
    let modules = PathBuf::from(env::var("OUT_DIR")?).join("qt-build-utils/qml_modules");
    match std::fs::remove_file(modules.join("Hearth/Design/plugin.qmltypes")) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}
