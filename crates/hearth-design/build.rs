//! With the `qt` feature, builds the `Hearth.Design` QML module, with the
//! bridges of `Icons`, `Glyphs`, `Panels`, `Controller` and `TextEntryView`, and exports
//! it to the crates that depend on this one.
//!
//! Qt is found through qmake: `QMAKE`, or `qmake6` or `qmake` on `PATH`.

use std::error::Error;

#[cfg(feature = "qt")]
use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};

fn main() -> Result<(), Box<dyn Error>> {
    #[cfg(feature = "qt")]
    build_module()?;
    println!("cargo:rerun-if-changed=build.rs");
    Ok(())
}

#[cfg(feature = "qt")]
fn build_module() -> Result<(), Box<dyn Error>> {
    hearth_qt_build::forget_types_of_last_build("Hearth.Design")?;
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
        .qml_file("qml/Pages.qml")
        .qml_file("qml/RowList.qml")
        .qml_file("qml/ControllerGlyph.qml")
        .qml_file("qml/HintBar.qml")
        .qml_file("qml/Lift.qml")
        .qml_file("qml/Tap.qml")
        .qml_file("qml/Nudge.qml")
        .qml_file("qml/Spinner.qml")
        .qml_file("qml/RowFrame.qml")
        .qml_file("qml/PillButton.qml")
        .qml_file("qml/DialogCard.qml")
        .qml_file("qml/DialogButtons.qml")
        .qml_file("qml/DialogLayer.qml")
        .qml_file("qml/BootScene.qml")
        .qml_file("qml/FocusRing.qml")
        .qml_file("qml/Keyboard.qml")
        .qml_file("qml/KeyboardKey.qml")
        .qml_file("qml/KeyGlyph.qml")
        .qml_file("qml/EntryField.qml")
        .qml_file("qml/Toggle.qml");
    CxxQtBuilder::new_qml_module(module)
        // Only the directory of the headers: cxx-qt-build watches it for changes, and
        // writes `.qmlls.ini` at the root, so the second build would start over.
        .crate_include_root(Some("cpp".to_owned()))
        .qt_module("Quick")
        .file("src/bridge.rs")
        .file("src/panels_bridge.rs")
        .cpp_file("cpp/panels.h")
        .cpp_file("cpp/panels.cpp")
        .file("src/text_entry_bridge.rs")
        .build()
        .export();
    println!("cargo:rerun-if-changed=qml");
    println!("cargo:rerun-if-changed=assets");
    Ok(())
}
