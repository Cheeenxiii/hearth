//! Builds the QML module and the C++ host with cxx-qt, and generates the
//! `hearth_shell_v1` client from the protocol XML.

use std::error::Error;
use std::path::Path;

use cxx_qt_build::{CxxQtBuilder, QmlModule};
use hearth_qt_build::Qt;

const PROTOCOL: &str = "../../protocols/wayland/hearth-shell-v1.xml";

fn main() -> Result<(), Box<dyn Error>> {
    let protocol = Qt::find()?.wayland_client(Path::new(PROTOCOL))?;
    hearth_qt_build::compile_translations()?;
    hearth_qt_build::forget_types_of_last_build("Hearth.Recovery")?;
    let module = QmlModule::new("Hearth.Recovery")
        .depend("QtQuick")
        .depend("Hearth.Design")
        .qml_file("qml/RecoveryWindow.qml")
        .qml_file("qml/FailureScreen.qml")
        .qml_file("qml/EraseDialog.qml");
    let builder = CxxQtBuilder::new_qml_module(module)
        // Only the directory of the headers: cxx-qt-build watches it for changes, and
        // writes `.qmlls.ini` at the root, so the second build would start over.
        .crate_include_root(Some("cpp".to_owned()))
        .qt_module("Quick")
        .qt_module("WaylandClient")
        .files(["src/bridge/controller.rs", "src/bridge/host.rs"])
        .cpp_file("cpp/recovery_host.h")
        .cpp_file("cpp/recovery_host.cpp");
    // SAFETY: only a source file and include directories are added; cxx-qt's own
    // settings are left as they are.
    #[allow(unsafe_code)]
    let builder = unsafe {
        builder.cc_builder(|cc| {
            // Not a `cpp_file`, which cxx-qt-build watches: this script writes the
            // file, so every build would run it again.
            cc.file(&protocol.source);
            cc.includes(&protocol.includes);
        })
    };
    builder.build();
    println!("cargo:rerun-if-changed=qml");
    Ok(())
}
