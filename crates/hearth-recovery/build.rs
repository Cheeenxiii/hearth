//! Builds the QML module and the controller with cxx-qt, and compiles the
//! translations.

use std::error::Error;

use cxx_qt_build::{CxxQtBuilder, QmlModule};

fn main() -> Result<(), Box<dyn Error>> {
    hearth_qt_build::compile_translations()?;
    hearth_qt_build::forget_types_of_last_build("Hearth.Recovery")?;
    let module = QmlModule::new("Hearth.Recovery")
        .depend("QtQuick")
        .depend("Hearth.Design")
        .qml_file("qml/RecoveryWindow.qml")
        .qml_file("qml/FailureScreen.qml")
        .qml_file("qml/EraseDialog.qml");
    CxxQtBuilder::new_qml_module(module)
        // Only the directory of the headers: cxx-qt-build watches it for changes, and
        // writes `.qmlls.ini` at the root, so the second build would start over.
        .crate_include_root(Some("cpp".to_owned()))
        .qt_module("Quick")
        .file("src/bridge/controller.rs")
        .cpp_file("cpp/controller_factory.cpp")
        .build();
    println!("cargo:rerun-if-changed=qml");
    Ok(())
}
