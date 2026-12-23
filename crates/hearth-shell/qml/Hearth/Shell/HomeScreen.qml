import QtQuick
import Hearth.Design
import Hearth.Shell

// What the primary output shows: the recent row, the library, Settings, the
// installer, the first boot, Import, Profiles or a page of the options of a
// game, and the panel and dialogs over them. A launch stays on home: the
// chosen tile keeps its place.
WindowContent {
    id: root

    readonly property bool takesFocus: [Shell.Home, Shell.SettingsScreen, Shell.InstallerScreen, Shell.FirstBoot, Shell.ImportScreen, Shell.ProfilesScreen].includes(shell.screen) && showsFocus
    readonly property bool recentOpen: !shell.libraryOpen && !shell.settingsOpen && !setupOpen && !shell.importOpen && !shell.profilesOpen && !gamePageOpen
    readonly property bool libraryOpen: shell.libraryOpen && !gamePageOpen
    // Whether a page of the options panel is open over home.
    readonly property bool gamePageOpen: shell.detailsOpen || shell.buttonsOpen
    // The stages of Settings take its place.
    readonly property bool resetOpen: shell.settingsOpen && shell.settingsPlace === Shell.AtFactoryReset
    readonly property bool updateOpen: shell.settingsOpen && shell.settingsPlace === Shell.AtUpdateStage
    readonly property bool pairingOpen: shell.settingsOpen && shell.settingsPlace === Shell.AtPairing
    readonly property bool stageOpen: resetOpen || updateOpen || pairingOpen
    readonly property bool settingsOpen: shell.settingsOpen && !stageOpen
    readonly property bool setupOpen: shell.firstBootOpen || shell.installerOpen
    // Whether no layer is over home, so that it shows its focus. A launch is
    // not a layer: the chosen tile stays focused.
    readonly property bool showsFocus: !layered && !shell.optionsOpen && !shell.textEntry.open
    // Whether a dialog or the HOME menu is over what the window shows.
    readonly property bool layered: shell.screen === Shell.HomeMenu || shell.homeDialog !== Shell.NoDialog || shell.whoPlaysFocus >= 0 || shell.powerFocus >= 0 || shell.criticalFocus >= 0

    // The primary hint on a game.
    function playHint(game) {
        return {
            button: HintBar.Accept,
            label: game === shell.suspendedGame ? qsTr("Resume") : qsTr("Play")
        };
    }

    ready: recent.ready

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
        active: root.takesFocus && root.recentOpen && root.shell.systemFocus !== Shell.ProfileButton
        showsFocus: root.showsFocus
        enabled: root.recentOpen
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
        enabled: root.libraryOpen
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
        enabled: root.settingsOpen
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
        enabled: root.resetOpen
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
        enabled: root.updateOpen
        opacity: root.updateOpen ? 1 : 0
        visible: opacity > 0

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }
    }

    PairingStage {
        id: pairingStage

        anchors.fill: parent
        shell: root.shell
        metrics: metrics
        active: root.takesFocus && root.pairingOpen
        showsFocus: root.showsFocus
        enabled: root.pairingOpen
        opacity: root.pairingOpen ? 1 : 0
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
        enabled: root.shell.firstBootOpen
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
        enabled: root.shell.importOpen
        opacity: root.shell.importOpen ? 1 : 0
        visible: opacity > 0

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }
    }

    ProfilesView {
        id: profiles

        anchors.fill: parent
        shell: root.shell
        metrics: metrics
        active: root.takesFocus && root.shell.profilesOpen
        showsFocus: root.showsFocus
        enabled: root.shell.profilesOpen
        opacity: root.shell.profilesOpen ? 1 : 0
        visible: opacity > 0 && !textEntry.covers

        CrossFade on opacity {}
    }

    Binding {
        target: Motion
        property: "reduced"
        value: root.shell.reducedMotion
    }

    Connections {
        target: root.shell

        function onElementPressed() {
            Motion.pressed();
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

    GameButtons {
        id: gameButtons

        anchors.fill: parent
        shell: root.shell
        metrics: metrics
        active: root.shell.buttonsOpen && !root.shell.choosingButton && !root.layered && !root.shell.textEntry.open
        opacity: root.shell.buttonsOpen ? 1 : 0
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
        shell: root.shell
        showsTime: root.recentOpen

        ProfileButton {
            visible: root.recentOpen
            shell: root.shell
            metrics: metrics
            active: root.takesFocus && root.recentOpen
            showsFocus: root.showsFocus
        }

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
                if (root.shell.profilesOpen)
                    return profiles.title;
                if (root.shell.detailsOpen)
                    return qsTr("Game details");
                if (root.shell.buttonsOpen)
                    //: Where the buttons of a game are on the controller.
                    return qsTr("Buttons");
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

        visible: root.takesFocus || details.active || gameButtons.active || root.shell.launchCancellable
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
            if (root.shell.buttonsOpen)
                return gameButtons.hints;
            if (root.shell.launchCancellable)
                return [
                    {
                        button: HintBar.Back,
                        label: qsTr("Cancel")
                    }
                ];
            if (root.pairingOpen)
                return pairingStage.hints;
            if (root.stageOpen)
                return root.updateOpen ? updateStage.hints : resetStage.hints;
            if (root.settingsOpen)
                return settings.hints;
            if (root.shell.importOpen)
                return importView.hints;
            if (root.shell.profilesOpen)
                return profiles.hints;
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
        open: root.shell.optionsOpen && !root.gamePageOpen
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

    WhoPlaysDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.Home && root.shell.homeDialog === Shell.NoDialog && root.shell.powerFocus < 0 && root.shell.criticalFocus < 0
        panelWidth: root.shell.optionsOpen ? metrics.overlayPanelWidth : 0
        panelAtLeft: true
    }

    ConfirmDialog {
        shell: root.shell
        metrics: metrics
        kind: Shell.SwitchDialog
        dialog: root.shell.homeDialog
        focusIndex: root.shell.homeDialogFocus
        active: root.shell.screen === Shell.Home && root.shell.powerFocus < 0 && root.shell.criticalFocus < 0
        panelWidth: root.shell.optionsOpen ? metrics.overlayPanelWidth : 0
        panelAtLeft: true
    }

    ConfirmDialog {
        shell: root.shell
        metrics: metrics
        kind: Shell.CloseDialog
        dialog: root.shell.homeDialog
        focusIndex: root.shell.homeDialogFocus
        active: root.shell.screen === Shell.Home && root.shell.powerFocus < 0 && root.shell.criticalFocus < 0
        panelWidth: metrics.overlayPanelWidth
        panelAtLeft: true
    }

    ConfirmDialog {
        shell: root.shell
        metrics: metrics
        kind: Shell.SwitchProfileDialog
        dialog: root.shell.homeDialog
        focusIndex: root.shell.homeDialogFocus
        active: root.shell.screen === Shell.ProfilesScreen && root.shell.powerFocus < 0 && root.shell.criticalFocus < 0
    }

    RemoveProfileDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.ProfilesScreen && root.shell.powerFocus < 0 && root.shell.criticalFocus < 0
    }

    ChooseButtonDialog {
        shell: root.shell
        metrics: metrics
        active: !root.layered
    }

    StopImportDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.ImportScreen && root.shell.powerFocus < 0 && root.shell.criticalFocus < 0
    }

    ResetDialog {
        shell: root.shell
        metrics: metrics
        dialog: root.shell.homeDialog
        focusIndex: root.shell.homeDialogFocus
        active: root.shell.screen === Shell.SettingsScreen && root.shell.powerFocus < 0 && root.shell.criticalFocus < 0
    }

    InstallDialog {
        shell: root.shell
        metrics: metrics
        disk: installer.chosenDisk
        active: root.shell.screen === Shell.InstallerScreen && root.shell.powerFocus < 0 && root.shell.criticalFocus < 0
    }

    ForgetNetworkDialog {
        shell: root.shell
        metrics: metrics
        network: settings.network
        active: root.shell.screen === Shell.SettingsScreen && root.shell.powerFocus < 0 && root.shell.criticalFocus < 0
    }

    JoinDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.SettingsScreen && root.shell.powerFocus < 0 && root.shell.criticalFocus < 0
    }

    JoinFailedDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.SettingsScreen && root.shell.powerFocus < 0 && root.shell.criticalFocus < 0
    }

    CriticalBattery {
        shell: root.shell
        metrics: metrics
        here: root.shell.screen !== Shell.HomeMenu && !root.shell.layersOverGame && !root.shell.noControllerOpen
    }

    ForgetDeviceDialog {
        shell: root.shell
        metrics: metrics
        device: settings.device
        active: root.shell.screen === Shell.SettingsScreen && root.shell.powerFocus < 0
    }

    CompareCodeDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.SettingsScreen && root.shell.powerFocus < 0
    }

    TypeCodeDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.SettingsScreen && root.shell.powerFocus < 0
    }

    PowerMenu {
        shell: root.shell
        metrics: metrics
        here: root.shell.screen !== Shell.HomeMenu && !root.shell.layersOverGame
    }
}
