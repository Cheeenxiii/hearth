//! Builds the Qt side of the shell: the cxx and cxx-qt bridges, the C++
//! host, the `hearth_shell_v1` client generated from the protocol XML, and
//! the `Hearth.Shell` QML module.
//!
//! Qt is found through qmake: `QMAKE`, or `qmake6` or `qmake` on `PATH`.
//! ICU, which formats the time and date and knows the time zones, through
//! pkg-config.

use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};

const PROTOCOL: &str = "../../protocols/wayland/hearth-shell-v1.xml";

/// The locale of the source text of the interface.
const SOURCE_LOCALE: &str = "en_GB";

/// The `Hearth.Shell` QML module.
const QML_FILES: [&str; 106] = [
    "qml/Hearth/Shell/ShellWindow.qml",
    "qml/Hearth/Shell/WindowContent.qml",
    "qml/Hearth/Shell/Lift.qml",
    "qml/Hearth/Shell/HomeScreen.qml",
    "qml/Hearth/Shell/InstallerView.qml",
    "qml/Hearth/Shell/InstallDialog.qml",
    "qml/Hearth/Shell/HomeMenu.qml",
    "qml/Hearth/Shell/GameOptions.qml",
    "qml/Hearth/Shell/GameDetails.qml",
    "qml/Hearth/Shell/PanelGameHeader.qml",
    "qml/Hearth/Shell/NoticeLayer.qml",
    "qml/Hearth/Shell/NoController.qml",
    "qml/Hearth/Shell/Companion.qml",
    "qml/Hearth/Shell/CrossFade.qml",
    "qml/Hearth/Shell/RecentView.qml",
    "qml/Hearth/Shell/LibraryView.qml",
    "qml/Hearth/Shell/SettingsView.qml",
    "qml/Hearth/Shell/AboutPage.qml",
    "qml/Hearth/Shell/FactoryResetStage.qml",
    "qml/Hearth/Shell/FirstBootView.qml",
    "qml/Hearth/Shell/TimeZonePages.qml",
    "qml/Hearth/Shell/ClockRow.qml",
    "qml/Hearth/Shell/DateRow.qml",
    "qml/Hearth/Shell/TimeRow.qml",
    "qml/Hearth/Shell/ImportView.qml",
    "qml/Hearth/Shell/ImportChoice.qml",
    "qml/Hearth/Shell/ImportHelp.qml",
    "qml/Hearth/Shell/StopImportDialog.qml",
    "qml/Hearth/Shell/UpdatePage.qml",
    "qml/Hearth/Shell/UpdateStage.qml",
    "qml/Hearth/Shell/ProfilesView.qml",
    "qml/Hearth/Shell/ProfileTiles.qml",
    "qml/Hearth/Shell/ProfilePage.qml",
    "qml/Hearth/Shell/AvatarGrid.qml",
    "qml/Hearth/Shell/WhoPlaysDialog.qml",
    "qml/Hearth/Shell/RemoveProfileDialog.qml",
    "qml/Hearth/Shell/StageTemplate.qml",
    "qml/Hearth/Shell/StepDots.qml",
    "qml/Hearth/Shell/ProgressBar.qml",
    "qml/Hearth/Shell/ScrollIndicator.qml",
    "qml/Hearth/Shell/DialogCard.qml",
    "qml/Hearth/Shell/DialogTemplate.qml",
    "qml/Hearth/Shell/DialogHeader.qml",
    "qml/Hearth/Shell/DialogButtons.qml",
    "qml/Hearth/Shell/QuestionDialog.qml",
    "qml/Hearth/Shell/ConfirmDialog.qml",
    "qml/Hearth/Shell/ResetDialog.qml",
    "qml/Hearth/Shell/JoinDialog.qml",
    "qml/Hearth/Shell/JoinFailedDialog.qml",
    "qml/Hearth/Shell/ForgetNetworkDialog.qml",
    "qml/Hearth/Shell/NetworkPage.qml",
    "qml/Hearth/Shell/DevicePage.qml",
    "qml/Hearth/Shell/ForgetDeviceDialog.qml",
    "qml/Hearth/Shell/PairingStage.qml",
    "qml/Hearth/Shell/CompareCodeDialog.qml",
    "qml/Hearth/Shell/TypeCodeDialog.qml",
    "qml/Hearth/Shell/CriticalBattery.qml",
    "qml/Hearth/Shell/PowerMenu.qml",
    "qml/Hearth/Shell/TextEntryScreen.qml",
    "qml/Hearth/Shell/EntryField.qml",
    "qml/Hearth/Shell/Keyboard.qml",
    "qml/Hearth/Shell/KeyboardKey.qml",
    "qml/Hearth/Shell/KeyGlyph.qml",
    "qml/Hearth/Shell/ControllerGlyph.qml",
    "qml/Hearth/Shell/GameArt.qml",
    "qml/Hearth/Shell/GameButtons.qml",
    "qml/Hearth/Shell/ButtonCallout.qml",
    "qml/Hearth/Shell/CalloutLine.qml",
    "qml/Hearth/Shell/ControllerDrawing.qml",
    "qml/Hearth/Shell/ChooseButtonDialog.qml",
    "qml/Hearth/Shell/GameTile.qml",
    "qml/Hearth/Shell/GamePicture.qml",
    "qml/Hearth/Shell/LibraryTile.qml",
    "qml/Hearth/Shell/EmptySlot.qml",
    "qml/Hearth/Shell/SystemButton.qml",
    "qml/Hearth/Shell/ProfileButton.qml",
    "qml/Hearth/Shell/ProfileTile.qml",
    "qml/Hearth/Shell/Avatar.qml",
    "qml/Hearth/Shell/FocusRing.qml",
    "qml/Hearth/Shell/Nudge.qml",
    "qml/Hearth/Shell/HintBar.qml",
    "qml/Hearth/Shell/Tabs.qml",
    "qml/Hearth/Shell/StatusBar.qml",
    "qml/Hearth/Shell/StatusGroup.qml",
    "qml/Hearth/Shell/BatteryLevel.qml",
    "qml/Hearth/Shell/Clock.qml",
    "qml/Hearth/Shell/ControllerStatus.qml",
    "qml/Hearth/Shell/DisplayModeIcon.qml",
    "qml/Hearth/Shell/PlayerDot.qml",
    "qml/Hearth/Shell/ToneIcon.qml",
    "qml/Hearth/Shell/RowFrame.qml",
    "qml/Hearth/Shell/MenuRow.qml",
    "qml/Hearth/Shell/MenuRuler.qml",
    "qml/Hearth/Shell/LevelRow.qml",
    "qml/Hearth/Shell/LevelIndicator.qml",
    "qml/Hearth/Shell/LevelValue.qml",
    "qml/Hearth/Shell/ChoiceRow.qml",
    "qml/Hearth/Shell/ChoiceList.qml",
    "qml/Hearth/Shell/ChoicePage.qml",
    "qml/Hearth/Shell/EditedRow.qml",
    "qml/Hearth/Shell/RowList.qml",
    "qml/Hearth/Shell/Toggle.qml",
    "qml/Hearth/Shell/PillButton.qml",
    "qml/Hearth/Shell/ButtonStack.qml",
    "qml/Hearth/Shell/Spinner.qml",
    "qml/Hearth/Shell/UiText.qml",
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
    // Probed without its link flags, which follow Qt's below: a system
    // directory in ICU's flags must not take precedence over Qt's own.
    let icu = ["icu-i18n", "icu-uc"]
        .into_iter()
        .map(|library| {
            pkg_config::Config::new()
                .cargo_metadata(false)
                .probe(library)
        })
        .collect::<Result<Vec<_>, _>>()?;

    compile_translations(Path::new(&query(&qmake, "QT_HOST_BINS")?))?;

    // QtWaylandClient's window and screen classes are private API; their
    // headers include those of QtGui, QtCore and QtWaylandGlobal.
    let private_includes: Vec<PathBuf> = ["QtCore", "QtGui", "QtWaylandGlobal", "QtWaylandClient"]
        .iter()
        .flat_map(|module| {
            let private = headers.join(module).join(&version);
            [private.join(module), private]
        })
        .collect();

    forget_types_of_last_build()?;
    let module = QmlModule::new("Hearth.Shell")
        .depend("QtQuick")
        .depend("Hearth.Design")
        .depend("QtQuick.Shapes")
        .qml_file(QmlFile::from("qml/Hearth/Shell/Motion.qml").singleton(true))
        .qml_file(QmlFile::from("qml/Hearth/Shell/Strings.qml").singleton(true))
        .qml_file(QmlFile::from("qml/Hearth/Shell/ControllerGlyphs.qml").singleton(true))
        .qml_files(QML_FILES);
    let builder = CxxQtBuilder::new_qml_module(module)
        // Only the directory of the headers: cxx-qt-build watches it for changes, and
        // writes `.qmlls.ini` at the root, so the second build would start over.
        .crate_include_root(Some("cpp".to_owned()))
        .qt_module("Quick")
        .qt_module("WaylandClient")
        .files([
            "src/bridge/clock.rs",
            "src/bridge/input.rs",
            "src/bridge/language.rs",
            "src/bridge/controller.rs",
            "src/bridge/text_entry.rs",
            "src/bridge/host.rs",
        ])
        .cpp_file("cpp/drive_covers.h")
        .cpp_file("cpp/drive_covers.cpp")
        .cpp_file("cpp/home_window.h")
        .cpp_file("cpp/home_window.cpp")
        .cpp_file("cpp/language.h")
        .cpp_file("cpp/language.cpp")
        .cpp_file("cpp/shell_host.h")
        .cpp_file("cpp/shell_host.cpp")
        .cpp_file("cpp/time_zone.h")
        .cpp_file("cpp/time_zone.cpp")
        .cpp_file("cpp/wall_clock.h")
        .cpp_file("cpp/wall_clock.cpp");
    // SAFETY: only a source file and include directories are added; cxx-qt's own
    // settings are left as they are.
    #[allow(unsafe_code)]
    let builder = unsafe {
        builder.cc_builder(|cc| {
            // Not a `cpp_file`, which cxx-qt-build watches: this script writes the
            // file, so every build would run it again.
            cc.file(generated.join("qwayland-hearth-shell-v1.cpp"));
            cc.include(&generated);
            cc.includes(&private_includes);
            for library in &icu {
                cc.includes(&library.include_paths);
            }
        })
    };
    builder.build();
    for library in &icu {
        for path in &library.link_paths {
            println!("cargo:rustc-link-search=native={}", path.display());
        }
        for name in &library.libs {
            println!("cargo:rustc-link-lib={name}");
        }
    }

    println!("cargo:rerun-if-changed={PROTOCOL}");
    println!("cargo:rerun-if-changed=qml");
    println!("cargo:rerun-if-changed=translations");
    println!("cargo:rerun-if-env-changed=QMAKE");
    Ok(())
}

/// Removes the description of the module's types that the last build left.
///
/// cxx-qt-build 0.10 runs `qmlcachegen` before it writes this file. A first
/// build therefore compiles the QML without the module's types, and a later one
/// with those of the build before: the output differs, and `qmlcachegen` 6.12.1
/// crashes on CriticalBattery.qml.
fn forget_types_of_last_build() -> Result<(), Box<dyn Error>> {
    let modules = PathBuf::from(env::var("OUT_DIR")?).join("qt-build-utils/qml_modules");
    match std::fs::remove_file(modules.join("Hearth/Shell/plugin.qmltypes")) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Compiles each `translations/hearth_<locale>.ts`, and lists the locales
/// with their translations for `src/language.rs`.
fn compile_translations(host_bins: &Path) -> Result<(), Box<dyn Error>> {
    let out = PathBuf::from(env::var("OUT_DIR")?);
    let mut translations = BTreeMap::new();
    for entry in std::fs::read_dir("translations")? {
        let source = entry?.path();
        let locale = source
            .file_name()
            .and_then(|name| name.to_str()?.strip_prefix("hearth_")?.strip_suffix(".ts"))
            .ok_or_else(|| format!("{} is not hearth_<locale>.ts", source.display()))?
            .to_owned();
        let compiled = out.join(&locale).with_extension("qm");
        let mut lrelease = Command::new(host_bins.join("lrelease"));
        lrelease
            .args(["-silent", "-nounfinished"])
            .arg(&source)
            .arg("-qm")
            .arg(&compiled);
        run(&mut lrelease)?;
        translations.insert(locale, compiled);
    }
    let source = translations
        .keys()
        .position(|locale| locale == SOURCE_LOCALE)
        .ok_or("the source text has no file for its plural forms")?;
    let list: String = translations
        .iter()
        .map(|(locale, compiled)| format!("({locale:?}, include_bytes!({compiled:?})),\n"))
        .collect();
    std::fs::write(
        out.join("translations.rs"),
        format!(
            "static TRANSLATIONS: &[(&str, &[u8])] = &[\n{list}];\nconst SOURCE: usize = {source};\n"
        ),
    )?;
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
