import QtQuick
import Hearth.Design
import Hearth.Shell

// What the primary output shows: the recent row, the library, Settings, the
// installer, the first boot, Add, Import, Profiles, the album or a page of the options
// of a game, and the panel and dialogs over them. A launch stays on home: the
// chosen tile keeps its place.
WindowContent {
    id: root

    // Tells the page that shows from the others.
    readonly property string page: {
        if (shell.textEntry.open)
            return "text entry";
        if (shell.detailsOpen)
            return "details";
        if (shell.buttonsOpen)
            return "buttons";
        if (shell.firstBootOpen)
            return `first boot, ${firstBoot.page}`;
        if (shell.installerOpen)
            return `installer, step ${shell.installerStep}`;
        if (shell.addOpen)
            return shell.transfersOpen ? "transfers" : "add";
        if (shell.importOpen)
            return `import, step ${shell.importStep}`;
        if (shell.profilesOpen)
            return `profiles, place ${shell.profilesPlace}`;
        if (shell.albumOpen)
            return shell.pictureOpen ? "picture" : "album";
        if (!shell.settingsOpen)
            return shell.libraryOpen ? "library" : "recent";
        switch (shell.settingsPlace) {
        case Shell.AtUpdateStage:
            return `update, step ${shell.updateStep}`;
        case Shell.AtFactoryReset:
            return "factory reset";
        case Shell.AtPairing:
            return "pairing";
        case Shell.AtPlayerOrder:
            return "player order";
        default:
            return "settings";
        }
    }
    readonly property bool takesFocus: [Shell.Home, Shell.SettingsScreen, Shell.InstallerScreen, Shell.FirstBoot, Shell.AddScreen, Shell.ImportScreen, Shell.ProfilesScreen, Shell.AlbumScreen].includes(shell.screen) && showsFocus
    readonly property bool recentOpen: !shell.libraryOpen && !shell.settingsOpen && !setupOpen && !shell.addOpen && !shell.importOpen && !shell.profilesOpen && !shell.albumOpen && !gamePageOpen
    readonly property bool libraryOpen: shell.libraryOpen && !gamePageOpen
    // Whether a page of the options panel is open over home.
    readonly property bool gamePageOpen: shell.detailsOpen || shell.buttonsOpen
    // The stages of Settings take its place.
    readonly property bool resetOpen: shell.settingsOpen && shell.settingsPlace === Shell.AtFactoryReset
    readonly property bool updateOpen: shell.settingsOpen && shell.settingsPlace === Shell.AtUpdateStage
    readonly property bool pairingOpen: shell.settingsOpen && shell.settingsPlace === Shell.AtPairing
    readonly property bool playerOrderOpen: shell.settingsOpen && shell.settingsPlace === Shell.AtPlayerOrder
    readonly property bool stageOpen: resetOpen || updateOpen || pairingOpen || playerOrderOpen
    readonly property bool settingsOpen: shell.settingsOpen && !stageOpen
    readonly property bool setupOpen: shell.firstBootOpen || shell.installerOpen
    readonly property int pickedPictures: shell.albumPicked.filter(picked => picked).length
    readonly property bool gridOpen: shell.albumOpen && !shell.pictureOpen
    // Whether no layer is over home, so that it shows its focus. A launch is
    // not a layer: the chosen tile stays focused.
    readonly property bool showsFocus: !layered && !shell.optionsOpen && shell.albumOptionFocus < 0 && !shell.textEntry.open
    // Whether a dialog or quick access is over what the window shows.
    readonly property bool layered: shell.screen === Shell.QuickAccess || shell.homeDialog !== Shell.NoDialog || shell.whoPlaysFocus >= 0 || shell.albumDriveFocus >= 0 || shell.systemLayerOpen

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

    Pages {
        anchors.fill: parent
        page: root.page

        Item {
            anchors.fill: parent
            visible: !root.shell.textEntry.open

            RecentView {
                id: recent

                anchors.fill: parent
                shell: root.shell
                metrics: metrics
                active: root.takesFocus && root.recentOpen && root.shell.systemFocus !== Shell.ProfileButton
                takesTouch: root.takesFocus && root.recentOpen
                finger: root.finger
                showsFocus: root.showsFocus
                visible: root.recentOpen
            }

            LibraryView {
                anchors.fill: parent
                shell: root.shell
                metrics: metrics
                hintsLeft: hintBar.x
                active: root.takesFocus && root.libraryOpen
                finger: root.finger
                showsFocus: root.showsFocus
                visible: root.libraryOpen
            }

            SettingsView {
                id: settings

                anchors.fill: parent
                shell: root.shell
                metrics: metrics
                active: root.takesFocus && root.settingsOpen
                showsFocus: root.showsFocus
                visible: root.settingsOpen
            }

            FactoryResetStage {
                id: resetStage

                anchors.fill: parent
                shell: root.shell
                metrics: metrics
                active: root.takesFocus && root.resetOpen
                showsFocus: root.showsFocus
                visible: root.resetOpen
            }

            UpdateStage {
                id: updateStage

                anchors.fill: parent
                shell: root.shell
                metrics: metrics
                active: root.takesFocus && root.updateOpen
                showsFocus: root.showsFocus
                visible: root.updateOpen
            }

            PairingStage {
                id: pairingStage

                anchors.fill: parent
                shell: root.shell
                metrics: metrics
                active: root.takesFocus && root.pairingOpen
                showsFocus: root.showsFocus
                visible: root.pairingOpen
            }

            PlayerOrderStage {
                id: playerOrderStage

                anchors.fill: parent
                shell: root.shell
                metrics: metrics
                active: root.takesFocus && root.playerOrderOpen
                glyph: hintBar.glyph(HintBar.Accept)
                visible: root.playerOrderOpen
            }

            FirstBootView {
                id: firstBoot

                anchors.fill: parent
                shell: root.shell
                metrics: metrics
                active: root.takesFocus && root.shell.firstBootOpen
                showsFocus: root.showsFocus
                confirmGlyph: hintBar.glyph(HintBar.Accept)
                visible: root.shell.firstBootOpen
            }

            InstallerView {
                id: installer

                anchors.fill: parent
                shell: root.shell
                metrics: metrics
                active: root.takesFocus && root.shell.installerOpen
                showsFocus: root.showsFocus
                visible: root.shell.installerOpen
            }

            AddView {
                id: addView

                anchors.fill: parent
                shell: root.shell
                metrics: metrics
                active: root.takesFocus && root.shell.addOpen
                showsFocus: root.showsFocus
                visible: root.shell.addOpen
            }

            ImportView {
                id: importView

                anchors.fill: parent
                shell: root.shell
                metrics: metrics
                active: root.takesFocus && root.shell.importOpen
                showsFocus: root.showsFocus
                visible: root.shell.importOpen
            }

            ProfilesView {
                id: profiles

                anchors.fill: parent
                shell: root.shell
                metrics: metrics
                active: root.takesFocus && root.shell.profilesOpen
                showsFocus: root.showsFocus
                visible: root.shell.profilesOpen
            }

            AlbumView {
                id: album

                anchors.fill: parent
                shell: root.shell
                metrics: metrics
                hintsLeft: hintBar.x
                active: root.takesFocus && root.gridOpen
                showsFocus: root.showsFocus
                visible: root.gridOpen
            }

            AlbumPlayer {
                anchors.fill: parent
                shell: root.shell
                metrics: metrics
                active: root.takesFocus && root.shell.pictureOpen
                visible: root.shell.pictureOpen
            }

            GameDetails {
                id: details

                anchors.fill: parent
                shell: root.shell
                metrics: metrics
                active: root.shell.detailsOpen && !root.layered && !root.shell.textEntry.open
                visible: root.shell.detailsOpen
            }

            GameButtons {
                id: gameButtons

                anchors.fill: parent
                shell: root.shell
                metrics: metrics
                active: root.shell.buttonsOpen && !root.shell.choosingButton && !root.layered && !root.shell.textEntry.open
                visible: root.shell.buttonsOpen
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

                UiText {
                    visible: !root.recentOpen && !root.stageOpen && !root.shell.addOpen && !root.shell.importOpen && !root.shell.pictureOpen && (!root.setupOpen || firstBoot.picturesOpen)
                    metrics: metrics
                    textStyle: UiText.Title
                    text: {
                        if (root.shell.profilesOpen || firstBoot.picturesOpen)
                            return profiles.title;
                        if (root.shell.detailsOpen)
                            return qsTr("Game details");
                        if (root.shell.buttonsOpen)
                            //: Where the buttons of a game are on the controller.
                            return qsTr("Buttons");
                        if (root.shell.albumSelecting)
                            //: The title of the album while the player chooses pictures.
                            return qsTr("%Ln selected", "", root.pickedPictures);
                        if (root.shell.albumOpen)
                            return qsTr("Album");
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

                UiText {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: root.gridOpen && root.shell.albumPictures > 0 && !root.shell.albumSelecting
                    metrics: metrics
                    textStyle: UiText.Label
                    color: Tokens.textTertiary
                    //: How much the album holds: %L1 pictures, which weigh %2: "34 · 412 MB".
                    text: qsTr("%L1 · %2").arg(root.shell.albumPictures).arg(Strings.size(root.shell.albumBytes))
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

                visible: root.takesFocus && !root.shell.pictureOpen || details.active || gameButtons.active || root.shell.launchCancellable
                anchors.right: parent.right
                anchors.rightMargin: metrics.marginX
                metrics: metrics
                buttonLabels: root.shell.buttonLabels
                confirmsRight: root.shell.confirmsRight
                takesTouch: root.libraryOpen || root.shell.launchCancellable
                onBackTapped: finger => root.shell.touchBack(finger)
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
                        return details.hints;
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
                    if (root.playerOrderOpen)
                        return playerOrderStage.hints;
                    if (root.stageOpen)
                        return root.updateOpen ? updateStage.hints : resetStage.hints;
                    if (root.settingsOpen)
                        return settings.hints;
                    if (root.shell.addOpen)
                        return addView.hints;
                    if (root.shell.importOpen)
                        return importView.hints;
                    if (root.shell.profilesOpen)
                        return profiles.hints;
                    if (root.shell.albumOpen)
                        return album.hints;
                    if (root.shell.libraryOpen) {
                        const game = root.shell.libraryGame;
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
                showsFocus: !root.layered
            }

            AlbumOptions {
                anchors.fill: parent
                shell: root.shell
                metrics: metrics
                showsFocus: !root.layered
            }
        }

        TextEntryScreen {
            anchors.fill: parent
            shell: root.shell
            metrics: metrics
            active: !root.layered
        }
    }

    WhoPlaysDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.Home && root.shell.homeDialog === Shell.NoDialog && !root.shell.systemLayerOpen
        panelWidth: root.shell.optionsOpen ? metrics.overlayPanelWidth : 0
        panelAtLeft: true
    }

    ConfirmDialog {
        shell: root.shell
        metrics: metrics
        kind: Shell.SwitchDialog
        takesTouch: true
        dialog: root.shell.homeDialog
        focusIndex: root.shell.homeDialogFocus
        active: root.shell.screen === Shell.Home && !root.shell.systemLayerOpen
        panelWidth: root.shell.optionsOpen ? metrics.overlayPanelWidth : 0
        panelAtLeft: true
    }

    ConfirmDialog {
        shell: root.shell
        metrics: metrics
        kind: Shell.CloseDialog
        dialog: root.shell.homeDialog
        focusIndex: root.shell.homeDialogFocus
        active: root.shell.screen === Shell.Home && !root.shell.systemLayerOpen
        panelWidth: metrics.overlayPanelWidth
        panelAtLeft: true
    }

    ConfirmDialog {
        shell: root.shell
        metrics: metrics
        kind: Shell.SwitchProfileDialog
        dialog: root.shell.homeDialog
        focusIndex: root.shell.homeDialogFocus
        active: root.shell.screen === Shell.ProfilesScreen && !root.shell.systemLayerOpen
    }

    RemoveGameDialog {
        shell: root.shell
        metrics: metrics
        active: [Shell.Home, Shell.SettingsScreen].includes(root.shell.screen) && root.shell.powerFocus < 0 && root.shell.criticalFocus < 0
        panelWidth: root.shell.detailsOpen || root.shell.settingsOpen ? 0 : metrics.overlayPanelWidth
        panelAtLeft: true
    }

    DeleteSaveDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.SettingsScreen && root.shell.powerFocus < 0 && root.shell.criticalFocus < 0
    }

    ForgetDriveDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.SettingsScreen && root.shell.powerFocus < 0 && root.shell.criticalFocus < 0
    }

    PrepareDriveDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.SettingsScreen && root.shell.powerFocus < 0 && root.shell.criticalFocus < 0
    }

    RemoveProfileDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.ProfilesScreen && !root.shell.systemLayerOpen
    }

    CopyDriveDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.AlbumScreen && !root.shell.systemLayerOpen
        panelWidth: metrics.overlayPanelWidth
        panelAtLeft: true
    }

    DeletePicturesDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.AlbumScreen && !root.shell.systemLayerOpen
        panelWidth: metrics.overlayPanelWidth
        panelAtLeft: true
    }

    CopyPicturesDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.AlbumScreen && !root.shell.systemLayerOpen
    }

    ChooseButtonDialog {
        shell: root.shell
        metrics: metrics
        active: !root.layered
    }

    StopImportDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.ImportScreen && !root.shell.systemLayerOpen
    }

    ResetDialog {
        shell: root.shell
        metrics: metrics
        dialog: root.shell.homeDialog
        focusIndex: root.shell.homeDialogFocus
        active: root.shell.screen === Shell.SettingsScreen && !root.shell.systemLayerOpen
    }

    InstallDialog {
        shell: root.shell
        metrics: metrics
        disk: installer.chosenDisk
        active: root.shell.screen === Shell.InstallerScreen && !root.shell.systemLayerOpen
    }

    ForgetNetworkDialog {
        shell: root.shell
        metrics: metrics
        network: settings.network
        active: root.shell.screen === Shell.SettingsScreen && !root.shell.systemLayerOpen
    }

    JoinDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.SettingsScreen && !root.shell.systemLayerOpen
    }

    JoinFailedDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.SettingsScreen && !root.shell.systemLayerOpen
    }

    ForgetDeviceDialog {
        shell: root.shell
        metrics: metrics
        device: settings.device
        active: root.shell.screen === Shell.SettingsScreen && !root.shell.systemLayerOpen
    }

    CompareCodeDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.SettingsScreen && !root.shell.systemLayerOpen
    }

    TypeCodeDialog {
        shell: root.shell
        metrics: metrics
        active: root.shell.screen === Shell.SettingsScreen && !root.shell.systemLayerOpen
    }

    CriticalBattery {
        shell: root.shell
        metrics: metrics
        here: root.shell.screen !== Shell.QuickAccess && !root.shell.layersOverGame && !root.shell.noControllerOpen
    }

    PowerMenu {
        shell: root.shell
        metrics: metrics
        here: root.shell.screen !== Shell.QuickAccess && !root.shell.layersOverGame
    }
}
