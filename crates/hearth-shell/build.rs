//! Builds the Qt side of the shell: the cxx and cxx-qt bridges, the C++
//! host, the `hearth_shell_v1` client generated from the protocol XML, and
//! the `Hearth.Shell` QML module.
//!
//! Qt is found through qmake: `QMAKE`, or `qmake6` or `qmake` on `PATH`.

use std::env;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;

use cxx_qt_build::{CxxQtBuilder, QResource, QResources, QmlFile, QmlModule};

const PROTOCOL: &str = "../../protocols/wayland/hearth-shell-v1.xml";

/// The `Hearth.Shell` QML module.
const QML_FILES: [&str; 19] = [
    "qml/Hearth/Shell/HomeScreen.qml",
    "qml/Hearth/Shell/HomeMenu.qml",
    "qml/Hearth/Shell/NoticeLayer.qml",
    "qml/Hearth/Shell/RecentView.qml",
    "qml/Hearth/Shell/LibraryView.qml",
    "qml/Hearth/Shell/ConfirmDialog.qml",
    "qml/Hearth/Shell/GameTile.qml",
    "qml/Hearth/Shell/LibraryTile.qml",
    "qml/Hearth/Shell/SystemButton.qml",
    "qml/Hearth/Shell/FocusRing.qml",
    "qml/Hearth/Shell/Nudge.qml",
    "qml/Hearth/Shell/HintBar.qml",
    "qml/Hearth/Shell/StatusBar.qml",
    "qml/Hearth/Shell/Clock.qml",
    "qml/Hearth/Shell/MenuRow.qml",
    "qml/Hearth/Shell/PillButton.qml",
    "qml/Hearth/Shell/Spinner.qml",
    "qml/Hearth/Shell/Icon.qml",
    "qml/Hearth/Shell/UiText.qml",
];

/// The `Hearth.Design` QML module (`docs/design/design-system.md`), served
/// from `qrc:/qt/qml`, the default QML import path.
const DESIGN_MODULE: [&str; 3] = [
    "qml/Hearth/Design/qmldir",
    "qml/Hearth/Design/Tokens.qml",
    "qml/Hearth/Design/Metrics.qml",
];

/// Vendored icons, served as `qrc:/<path in the crate>`.
const ICONS: [&str; 4] = [
    "assets/material-symbols/grid_view.svg",
    "assets/material-symbols/progress_activity.svg",
    "assets/material-symbols/usb.svg",
    "assets/material-symbols/warning.svg",
];

fn main() -> Result<(), Box<dyn Error>> {
    let qmake = qmake()?;
    let headers = PathBuf::from(query(&qmake, "QT_INSTALL_HEADERS")?);
    let version = query(&qmake, "QT_VERSION")?;
    let libexecs = PathBuf::from(query(&qmake, "QT_HOST_LIBEXECS")?);

    let generated = PathBuf::from(env::var("OUT_DIR")?).join("wayland");
    std::fs::create_dir_all(&generated)?;
    let protocol = Path::new(PROTOCOL);
    let qt_scanner = libexecs.join("qtwaylandscanner");
    for (mode, file) in [
        ("client-header", "wayland-hearth-shell-v1-client-protocol.h"),
        ("private-code", "hearth-shell-v1-protocol.c"),
    ] {
        let mut scanner = Command::new("wayland-scanner");
        scanner.arg(mode).arg(protocol).arg(generated.join(file));
        run(&mut scanner)?;
    }
    for (mode, file) in [
        ("client-header", "qwayland-hearth-shell-v1.h"),
        ("client-code", "qwayland-hearth-shell-v1.cpp"),
    ] {
        let mut scanner = Command::new(&qt_scanner);
        scanner.arg(mode).arg(protocol);
        std::fs::write(generated.join(file), run(&mut scanner)?)?;
    }
    cc::Build::new()
        .file(generated.join("hearth-shell-v1-protocol.c"))
        .compile("hearth-shell-v1-protocol");
    println!("cargo:rustc-link-lib=wayland-client");

    // QtWaylandClient's window and screen classes are private API; their
    // headers include those of QtGui, QtCore and QtWaylandGlobal.
    let private_includes: Vec<PathBuf> = ["QtCore", "QtGui", "QtWaylandGlobal", "QtWaylandClient"]
        .iter()
        .flat_map(|module| {
            let private = headers.join(module).join(&version);
            [private.join(module), private]
        })
        .collect();

    let module = QmlModule::new("Hearth.Shell")
        .depend("QtQuick")
        .qml_file(QmlFile::from("qml/Hearth/Shell/Strings.qml").singleton(true))
        .qml_files(QML_FILES);
    // A resource's path is its prefix followed by its path in the crate.
    let resources = QResources::new()
        .resource(QResource::new().prefix("/qt").files(DESIGN_MODULE))
        .resource(QResource::new().prefix("/").files(ICONS));
    let builder = CxxQtBuilder::new_qml_module(module)
        .qt_module("Quick")
        .qt_module("WaylandClient")
        .files([
            "src/bridge/input.rs",
            "src/bridge/controller.rs",
            "src/bridge/host.rs",
        ])
        .cpp_file("cpp/shell_host.h")
        .cpp_file("cpp/shell_host.cpp")
        .cpp_file(generated.join("qwayland-hearth-shell-v1.cpp"))
        .qrc_resources(resources);
    // SAFETY: only include directories are added; cxx-qt's own settings are
    // left as they are.
    #[allow(unsafe_code)]
    let builder = unsafe {
        builder.cc_builder(|cc| {
            cc.include(&generated);
            cc.includes(&private_includes);
        })
    };
    builder.build();

    println!("cargo:rerun-if-changed={PROTOCOL}");
    println!("cargo:rerun-if-changed=cpp");
    println!("cargo:rerun-if-changed=qml");
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-env-changed=QMAKE");
    Ok(())
}

fn qmake() -> Result<PathBuf, Box<dyn Error>> {
    if let Some(qmake) = env::var_os("QMAKE") {
        return Ok(qmake.into());
    }
    ["qmake6", "qmake"]
        .into_iter()
        .find(|qmake| {
            Command::new(qmake)
                .arg("-v")
                .output()
                .is_ok_and(|out| out.status.success())
        })
        .map(PathBuf::from)
        .ok_or_else(|| "qmake not found: set QMAKE or put qmake6 on PATH".into())
}

fn query(qmake: &Path, variable: &str) -> Result<String, Box<dyn Error>> {
    let mut command = Command::new(qmake);
    command.args(["-query", variable]);
    Ok(String::from_utf8(run(&mut command)?)?.trim().to_owned())
}

/// Runs a build tool and returns its standard output.
fn run(command: &mut Command) -> Result<Vec<u8>, Box<dyn Error>> {
    let output = command
        .output()
        .map_err(|error| format!("cannot run {command:?}: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "{command:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(output.stdout)
}
