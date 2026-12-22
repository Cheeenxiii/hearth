import QtQuick
import Hearth.Design
import Hearth.Shell

// The home window of the primary output: the recent row, the library,
// Settings, the installer, the first boot, Import or the details of a game, and the panel
// and dialogs over them. A launch stays on home: the chosen tile keeps its place.
Rectangle {
    id: root

    required property ShellController shell
    readonly property bool takesFocus: [Shell.Home, Shell.SettingsScreen, Shell.InstallerScreen, Shell.FirstBoot, Shell.ImportScreen].includes(shell.screen) && showsFocus
    readonly property bool recentOpen: !shell.libraryOpen && !shell.settingsOpen && !setupOpen && !shell.importOpen && !shell.detailsOpen
    readonly property bool libraryOpen: shell.libraryOpen && !shell.detailsOpen
    // The stages of Settings take its place.
    readonly property bool resetOpen: shell.settingsOpen && shell.settingsPlace === Shell.AtFactoryReset
    readonly property bool updateOpen: shell.settingsOpen && shell.settingsPlace === Shell.AtUpdateStage
    readonly property bool stageOpen: resetOpen || updateOpen
    readonly property bool settingsOpen: shell.settingsOpen && !stageOpen
    readonly property bool setupOpen: shell.firstBootOpen || shell.installerOpen
    // Whether no layer is over home, so that it shows its focus. A launch is
    // not a layer: the chosen tile stays focused.
    readonly property bool showsFocus: !layered && !shell.optionsOpen && !shell.textEntry.open
    // Whether a dialog or the HOME menu is over what the window shows.
    readonly property bool layered: shell.screen === Shell.HomeMenu || shell.homeDialog !== Shell.NoDialog || shell.powerFocus >= 0

    // The primary hint on a game.
    function playHint(game) {
        return {
            button: HintBar.Accept,
            label: game === shell.suspendedGame ? qsTr("Resume") : qsTr("Play")
        };
    }

    color: Tokens.bgBase

    Metrics {
        id: metrics

        viewHeight: root.height
        uiScale: root.shell.uiScale
    }

    RecentView {
        id: recent

        anchors.fill: parent
        shell: root.shell
        metrics: metrics
        active: root.takesFocus && root.recentOpen
        showsFocus: root.showsFocus
        opacity: root.recentOpen ? 1 : 0
        visible: opacity > 0 && !textEntry.covers

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }
    }

    LibraryView {
        anchors.fill: parent
        shell: root.shell
        metrics: metrics
        active: root.takesFocus && root.libraryOpen
        showsFocus: root.showsFocus
        opacity: root.libraryOpen ? 1 : 0
        visible: opacity > 0 && !textEntry.covers

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }
    }

    SettingsView {
        id: settings

        anchors.fill: parent
        shell: root.shell
        metrics: metrics
        active: root.takesFocus && root.settingsOpen
        showsFocus: root.showsFocus
        opacity: root.settingsOpen ? 1 : 0
        visible: opacity > 0 && !textEntry.covers

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }
    }

    FactoryResetStage {
        id: resetStage

        anchors.fill: parent
        shell: root.shell
        metrics: metrics
        active: root.takesFocus && root.resetOpen
        showsFocus: root.showsFocus
        opacity: root.resetOpen ? 1 : 0
        visible: opacity > 0

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }
    }

    UpdateStage {
        id: updateStage

        anchors.fill: parent
        shell: root.shell
        metrics: metrics
        active: root.takesFocus && root.updateOpen
        showsFocus: root.showsFocus
        opacity: root.updateOpen ? 1 : 0
        visible: opacity > 0

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }
    }

    FirstBootView {
        id: firstBoot

        anchors.fill: parent
        shell: root.shell
        metrics: metrics
        active: root.takesFocus && root.shell.firstBootOpen
        showsFocus: root.showsFocus
        confirmGlyph: hintBar.glyph(HintBar.Accept)
        opacity: root.shell.firstBootOpen ? 1 : 0
        visible: opacity > 0

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }
    }

    InstallerView {
        id: installer

        anchors.fill: parent
        shell: root.shell
        metrics: metrics
        active: root.takesFocus && root.shell.installerOpen
        showsFocus: root.showsFocus
        opacity: root.shell.installerOpen ? 1 : 0
        visible: opacity > 0

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }
    }

    ImportView {
        id: importView

        anchors.fill: parent
        shell: root.shell
        metrics: metrics
        active: root.takesFocus && root.shell.importOpen
        showsFocus: root.showsFocus
        opacity: root.shell.importOpen ? 1 : 0
        visible: opacity > 0

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }
    }

    Binding {
        target: WallClock
        property: "timeZone"
        value: root.shell.timeZone
        when: root.shell.timeZone !== ""
    }

    Binding {
        target: WallClock
        property: "hourCycle"
        value: root.shell.twelveHour ? WallClock.TwelveHour : WallClock.TwentyFourHour
    }

    GameDetails {
        id: details

        anchors.fill: parent
        shell: root.shell
        metrics: metrics
        active: root.shell.detailsOpen && !root.layered && !root.shell.textEntry.open
        opacity: root.shell.detailsOpen ? 1 : 0
        visible: opacity > 0 && !textEntry.covers

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }
    }

    StatusBar {
        metrics: metrics
        trailingHidden: root.shell.notices.length > 0

        ControllerStatus {
            visible: (root.stageOpen || root.shell.importOpen || root.setupOpen) && root.shell.players.length > 0
            metrics: metrics
            players: root.shell.players
        }

        UiText {
            visible: !root.recentOpen && !root.stageOpen && !root.shell.importOpen && !root.setupOpen
            metrics: metrics
            textStyle: UiText.Title
            text: {
                if (root.shell.detailsOpen)
                    return qsTr("Game details");
                return root.shell.settingsOpen ? qsTr("Settings") : qsTr("Library");
            }
        }

        UiText {
            anchors.verticalCenter: parent.verticalCenter
            visible: root.libraryOpen
            metrics: metrics
            textStyle: UiText.Label
            color: Tokens.textTertiary
            text: Strings.gameCount(root.shell.libraryGames)
        }
    }

    Row {
        visible: root.recentOpen
        anchors.left: parent.left
        anchors.leftMargin: metrics.marginX
        anchors.bottom: parent.bottom
        anchors.bottomMargin: metrics.marginBottom
        spacing: metrics.space5

        ControllerStatus {
            visible: root.shell.players.length > 0
            metrics: metrics
            players: root.shell.players
        }

        DisplayModeIcon {
            metrics: metrics
            mode: root.shell.displayMode
        }
    }

    HintBar {
        id: hintBar

        visible: root.takesFocus || details.active
        anchors.right: parent.right
        anchors.rightMargin: metrics.marginX
        metrics: metrics
        buttonLabels: root.shell.buttonLabels
        hints: {
            const open = {
                button: HintBar.Accept,
                label: qsTr("Open")
            };
            const back = {
                button: HintBar.Back,
                label: qsTr("Back")
            };
            if (root.shell.firstBootOpen)
                return firstBoot.hints;
            if (root.shell.installerOpen)
                return installer.hints;
            const options = {
                button: HintBar.Menu,
                //: What a button does: opens the options of the focused game.
                label: qsTr("Options")
            };
            if (root.shell.detailsOpen)
                return [back];
            if (root.stageOpen)
                return root.updateOpen ? updateStage.hints : resetStage.hints;
            if (root.settingsOpen)
                return settings.hints;
            if (root.shell.importOpen)
                return importView.hints;
            if (root.shell.libraryOpen) {
                const game = root.shell.gameAtRow(root.shell.libraryFocus);
                return game < 0 ? [back] : [options, back, root.playHint(game)];
            }
            if (recent.inSystemRow)
                return [back, open];
            if (recent.focusedGame >= 0)
                return [options, root.playHint(recent.focusedGame)];
            return recent.libraryFocused ? [open] : [];
        }
    }

    GameOptions {
        anchors.fill: parent
        shell: root.shell
        metrics: metrics
        open: root.shell.optionsOpen && !root.shell.detailsOpen
        showsFocus: !root.layered && !root.shell.textEntry.open
        visible: opacity > 0 && !textEntry.covers
    }

    TextEntryScreen {
        id: textEntry

        anchors.fill: parent
        shell: root.shell
        metrics: metrics
        active: !root.layered
    }

    ConfirmDialog {
        shell: root.shell
        metrics: metrics
        kind: Shell.SwitchDialog
        dialog: root.shell.homeDialog
        focusIndex: root.shell.homeDialogFocus
        active: root.shell.screen === Shell.Home && root.shell.powerFocus < 0
        panelWidth: root.shell.optionsOpen ? metrics.overlayPanelWidth : 0
        panelAtLeft: true
    }

    ConfirmDialog {
        shell: root.shell
        metrics: metrics
        kind: Shell.CloseDialog
        dialog: root.shell.homeDialog
        focusIndex: root.shell.homeDialogFocus
        active: root.shell.screen === Shell.Home && root.shell.powerFocus < 0
        panelWidth: metrics.overlayPanelWidth
        panelAtLeft: true
    }

    StopImportDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.ImportScreen && root.shell.powerFocus < 0
    }

    ResetDialog {
        shell: root.shell
        metrics: metrics
        dialog: root.shell.homeDialog
        focusIndex: root.shell.homeDialogFocus
        active: root.shell.screen === Shell.SettingsScreen && root.shell.powerFocus < 0
    }

    InstallDialog {
        shell: root.shell
        metrics: metrics
        disk: installer.chosenDisk
        active: root.shell.screen === Shell.InstallerScreen && root.shell.powerFocus < 0
    }

    PowerMenu {
        shell: root.shell
        metrics: metrics
        here: root.shell.screen !== Shell.HomeMenu
    }

    ShutdownScene {
        shell: root.shell
    }
}
