//! Builds the `Hearth.Design` QML module and exports it to the crates that
//! depend on this one.
//!
//! Qt is found through qmake: `QMAKE`, or `qmake6` or `qmake` on `PATH`.

use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};

fn main() {
    let module = QmlModule::new("Hearth.Design")
        .depend("QtQuick")
        .qml_file(QmlFile::from("qml/Tokens.qml").singleton(true))
        .qml_file("qml/Metrics.qml");
    CxxQtBuilder::new_qml_module(module)
        .qt_module("Quick")
        .build()
        .export();
    println!("cargo:rerun-if-changed=qml");
}
