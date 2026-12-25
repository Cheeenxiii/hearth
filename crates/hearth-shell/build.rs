//! Builds the Qt side of the shell: the cxx and cxx-qt bridges, the C++
//! host, the `hearth_shell_v1` client generated from the protocol XML, and
//! the `Hearth.Shell` QML module.
//!
//! ICU, which formats the time and date and knows the time zones, is found
//! through pkg-config.

use std::error::Error;
use std::path::Path;

use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};
use hearth_qt_build::Qt;

const PROTOCOLS: [&str; 4] = [
    "../../protocols/wayland/hearth-shell-v1.xml",
    "protocols/ext-idle-notify-v1.xml",
    "protocols/input-method-unstable-v2.xml",
    "protocols/virtual-keyboard-unstable-v1.xml",
];

/// The `Hearth.Shell` QML module.
const QML_FILES: [&str; 120] = [
    "qml/Hearth/Shell/ShellWindow.qml",
    "qml/Hearth/Shell/WindowContent.qml",
    "qml/Hearth/Shell/HomeScreen.qml",
    "qml/Hearth/Shell/InstallerView.qml",
    "qml/Hearth/Shell/InstallDialog.qml",
    "qml/Hearth/Shell/FirstFinger.qml",
    "qml/Hearth/Shell/QuickAccess.qml",
    "qml/Hearth/Shell/PanelGameHeader.qml",
    "qml/Hearth/Shell/NoticeLayer.qml",
    "qml/Hearth/Shell/NoController.qml",
    "qml/Hearth/Shell/Companion.qml",
    "qml/Hearth/Shell/RecentView.qml",
    "qml/Hearth/Shell/LibraryView.qml",
    "qml/Hearth/Shell/FocusedTitle.qml",
    "qml/Hearth/Shell/TitleWords.qml",
    "qml/Hearth/Shell/NameInText.qml",
    "qml/Hearth/Shell/NamedButton.qml",
    "qml/Hearth/Shell/ActionRow.qml",
    "qml/Hearth/Shell/GameActions.qml",
    "qml/Hearth/Shell/GamePage.qml",
    "qml/Hearth/Shell/ItemPage.qml",
    "qml/Hearth/Shell/LaunchCover.qml",
    "qml/Hearth/Shell/QuickAccessRow.qml",
    "qml/Hearth/Shell/QuickAccessSheet.qml",
    "qml/Hearth/Shell/SettingsView.qml",
    "qml/Hearth/Shell/SettingsPreview.qml",
    "qml/Hearth/Shell/Backdrop.qml",
    "qml/Hearth/Shell/ThemePreview.qml",
    "qml/Hearth/Shell/PicturePreview.qml",
    "qml/Hearth/Shell/KeyboardPreview.qml",
    "qml/Hearth/Shell/AboutPage.qml",
    "qml/Hearth/Shell/FactoryResetStage.qml",
    "qml/Hearth/Shell/FirstBootView.qml",
    "qml/Hearth/Shell/TimeZonePages.qml",
    "qml/Hearth/Shell/ClockRow.qml",
    "qml/Hearth/Shell/DateRow.qml",
    "qml/Hearth/Shell/TimeRow.qml",
    "qml/Hearth/Shell/AddView.qml",
    "qml/Hearth/Shell/TransferRow.qml",
    "qml/Hearth/Shell/ImportView.qml",
    "qml/Hearth/Shell/ImportChoice.qml",
    "qml/Hearth/Shell/ImportHelp.qml",
    "qml/Hearth/Shell/RecipePage.qml",
    "qml/Hearth/Shell/ReplaceProgramDialog.qml",
    "qml/Hearth/Shell/StopImportDialog.qml",
    "qml/Hearth/Shell/OptionsPanel.qml",
    "qml/Hearth/Shell/SidePanel.qml",
    "qml/Hearth/Shell/SortingPanel.qml",
    "qml/Hearth/Shell/PanelHeader.qml",
    "qml/Hearth/Shell/RemoveTransferDialog.qml",
    "qml/Hearth/Shell/TransferOptions.qml",
    "qml/Hearth/Shell/UpdateStage.qml",
    "qml/Hearth/Shell/ProfilesView.qml",
    "qml/Hearth/Shell/ProfileTiles.qml",
    "qml/Hearth/Shell/ProfilePage.qml",
    "qml/Hearth/Shell/AvatarGrid.qml",
    "qml/Hearth/Shell/WhoPlaysDialog.qml",
    "qml/Hearth/Shell/RemoveGameDialog.qml",
    "qml/Hearth/Shell/DeleteSaveDialog.qml",
    "qml/Hearth/Shell/StorageUsage.qml",
    "qml/Hearth/Shell/RemoveProfileDialog.qml",
    "qml/Hearth/Shell/StageTemplate.qml",
    "qml/Hearth/Shell/StepDots.qml",
    "qml/Hearth/Shell/ProgressBar.qml",
    "qml/Hearth/Shell/ScrollIndicator.qml",
    "qml/Hearth/Shell/DialogTemplate.qml",
    "qml/Hearth/Shell/DialogHeader.qml",
    "qml/Hearth/Shell/QuestionDialog.qml",
    "qml/Hearth/Shell/ConfirmDialog.qml",
    "qml/Hearth/Shell/ResetDialog.qml",
    "qml/Hearth/Shell/JoinDialog.qml",
    "qml/Hearth/Shell/JoinFailedDialog.qml",
    "qml/Hearth/Shell/ForgetNetworkDialog.qml",
    "qml/Hearth/Shell/NetworkPage.qml",
    "qml/Hearth/Shell/ControllerPage.qml",
    "qml/Hearth/Shell/ControllerTestPage.qml",
    "qml/Hearth/Shell/PlayerOrderStage.qml",
    "qml/Hearth/Shell/ForgetDeviceDialog.qml",
    "qml/Hearth/Shell/PairingStage.qml",
    "qml/Hearth/Shell/CompareCodeDialog.qml",
    "qml/Hearth/Shell/TypeCodeDialog.qml",
    "qml/Hearth/Shell/CriticalBattery.qml",
    "qml/Hearth/Shell/PowerMenu.qml",
    "qml/Hearth/Shell/TextEntryScreen.qml",
    "qml/Hearth/Shell/ProgramKeyboard.qml",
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
    "qml/Hearth/Shell/Tabs.qml",
    "qml/Hearth/Shell/StatusBar.qml",
    "qml/Hearth/Shell/StatusGroup.qml",
    "qml/Hearth/Shell/BatteryLevel.qml",
    "qml/Hearth/Shell/Clock.qml",
    "qml/Hearth/Shell/ControllerStatus.qml",
    "qml/Hearth/Shell/DiscMenu.qml",
    "qml/Hearth/Shell/DisplayModeIcon.qml",
    "qml/Hearth/Shell/PlayerDot.qml",
    "qml/Hearth/Shell/ToneIcon.qml",
    "qml/Hearth/Shell/MenuRow.qml",
    "qml/Hearth/Shell/MenuRuler.qml",
    "qml/Hearth/Shell/LevelRow.qml",
    "qml/Hearth/Shell/LevelIndicator.qml",
    "qml/Hearth/Shell/LevelValue.qml",
    "qml/Hearth/Shell/LostControllers.qml",
    "qml/Hearth/Shell/SystemDialog.qml",
    "qml/Hearth/Shell/ChoiceRow.qml",
    "qml/Hearth/Shell/ChoiceList.qml",
    "qml/Hearth/Shell/ChoicePage.qml",
    "qml/Hearth/Shell/EditedRow.qml",
    "qml/Hearth/Shell/ButtonStack.qml",
];

fn main() -> Result<(), Box<dyn Error>> {
    let qt = Qt::find()?;
    let protocols = PROTOCOLS
        .into_iter()
        .map(|protocol| qt.wayland_client(Path::new(protocol)))
        .collect::<Result<Vec<_>, _>>()?;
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

    hearth_qt_build::compile_translations()?;
    hearth_qt_build::forget_types_of_last_build("Hearth.Shell")?;
    let module = QmlModule::new("Hearth.Shell")
        .depend("QtQuick")
        .depend("Hearth.Design")
        .depend("QtQuick.Shapes")
        .qml_file(QmlFile::from("qml/Hearth/Shell/Strings.qml").singleton(true))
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
            "src/bridge/host.rs",
        ])
        .cpp_file("cpp/cover_provider.h")
        .cpp_file("cpp/cover_provider.cpp")
        .cpp_file("cpp/home_window.h")
        .cpp_file("cpp/home_window.cpp")
        .cpp_file("cpp/language.h")
        .cpp_file("cpp/language.cpp")
        .cpp_file("cpp/library_tab.h")
        .cpp_file("cpp/library_tab.cpp")
        .cpp_file("cpp/program_keyboard.h")
        .cpp_file("cpp/program_keyboard.cpp")
        .cpp_file("cpp/shell_host.h")
        .cpp_file("cpp/shell_host.cpp")
        .cpp_file("cpp/time_zone.h")
        .cpp_file("cpp/time_zone.cpp")
        .cpp_file("cpp/wall_clock.h")
        .cpp_file("cpp/wall_clock.cpp");
    // SAFETY: only source files and include directories are added; cxx-qt's own
    // settings are left as they are.
    #[allow(unsafe_code)]
    let builder = unsafe {
        builder.cc_builder(|cc| {
            // Not a `cpp_file`, which cxx-qt-build watches: this script writes the
            // files, so every build would run it again.
            for protocol in &protocols {
                cc.file(&protocol.source);
                cc.includes(&protocol.includes);
            }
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

    println!("cargo:rerun-if-changed=qml");
    Ok(())
}
