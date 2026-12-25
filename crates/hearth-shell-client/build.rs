//! Builds the C++ host of the windows with cxx-qt, generates the
//! `hearth_shell_v1` client from the protocol XML, and exports both to the
//! crates that depend on this one.

use std::error::Error;
use std::path::Path;

use cxx_qt_build::CxxQtBuilder;
use hearth_qt_build::Qt;

const PROTOCOL: &str = "../../protocols/wayland/hearth-shell-v1.xml";

fn main() -> Result<(), Box<dyn Error>> {
    let protocol = Qt::find()?.wayland_client(Path::new(PROTOCOL))?;
    let builder = CxxQtBuilder::new()
        // Only the directory of the headers: cxx-qt-build watches it for changes.
        .crate_include_root(Some("cpp".to_owned()))
        .qt_module("Quick")
        .qt_module("WaylandClient")
        .files(["src/button.rs", "src/host.rs"])
        .cpp_file("cpp/shell_client.h")
        .cpp_file("cpp/window_host.h")
        .cpp_file("cpp/window_host.cpp");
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
    builder.build().export();
    Ok(())
}
