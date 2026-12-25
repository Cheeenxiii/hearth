pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Quick access, a panel from the right over any screen, and what opens over
// it, or over the game without it. The compositor dims what is under the
// window, which is transparent elsewhere.
Item {
    id: root

    required property ShellController shell
    // Set by the host when it maps the window, and cleared when the window
    // must go; the panel then slides out, and `dismissed` follows once
    // nothing shows any more.
    property bool mapped: false
    // Whether the panel shows. It stays until the window goes, whatever then
    // comes to the front.
    property bool panelOpen: false
    readonly property bool gone: !mapped && panel.opacity === 0 && !confirmDialog.visible && !discMenu.visible && !lostControllers.visible && !criticalBattery.visible && !powerMenu.visible
    // How dark the compositor makes the outputs under the window.
    readonly property real dim: Tokens.scrimLight.a
    // Whether no layer is over the menu, so that it shows its focus.
    readonly property bool showsFocus: shell.menuDialog === Shell.NoDialog && shell.discFocus < 0 && !shell.systemLayerOpen
    readonly property bool takesFocus: shell.screen === Shell.QuickAccess && showsFocus
    readonly property int focusedEntry: shell.menuFocus >= 0 ? shell.menuEntries[shell.menuFocus] : -1
    readonly property int game: shell.suspendedGame
    // The transfer of the open installer, or empty.
    readonly property var installer: shell.sessionInstaller

    signal dismissed

    function icon(entry) {
        switch (entry) {
        case Shell.KeyboardEntry:
            return "keyboard";
        case Shell.ChangeDisc:
            return "disc";
        case Shell.CloseGame:
            return "x";
        case Shell.VolumeRow:
            return shell.muted || shell.volume <= 0 ? "speaker-x" : "speaker-high";
        case Shell.ScreenRow:
            return "monitor";
        case Shell.BrightnessRow:
            return "sun";
        case Shell.AirplaneEntry:
            return "airplane";
        case Shell.SleepEntry:
            return "moon";
        case Shell.PowerEntry:
            return "power";
        default:
            return "";
        }
    }

    function label(entry) {
        switch (entry) {
        case Shell.KeyboardEntry:
            //: Opens the on-screen keyboard over a program.
            return qsTr("Keyboard");
        case Shell.ChangeDisc:
            //: Opens the list of the discs of a game that comes on several.
            return qsTr("Change disc");
        case Shell.CloseGame:
            if (installer.title !== undefined)
                return Strings.stopInstalling;
            return shell.titleIsApp(game) ? qsTr("Close app") : qsTr("Close game");
        case Shell.ScreenRow:
            //: Which screens are on.
            return qsTr("Screen");
        case Shell.AirplaneEntry:
            return Strings.airplaneMode;
        case Shell.SleepEntry:
            //: Puts the console to sleep.
            return qsTr("Sleep");
        case Shell.PowerEntry:
            //: Opens the menu to restart or power off.
            return qsTr("Power");
        default:
            return "";
        }
    }

    function isLevel(entry) {
        return entry === Shell.VolumeRow || entry === Shell.BrightnessRow;
    }

    function level(entry) {
        return entry === Shell.VolumeRow ? shell.volume : shell.brightness;
    }

    // The controls of the console, then the game, then the ways to stop the
    // console.
    function group(entry) {
        switch (entry) {
        case Shell.VolumeRow:
        case Shell.ScreenRow:
        case Shell.BrightnessRow:
        case Shell.AirplaneEntry:
            return 0;
        case Shell.SleepEntry:
        case Shell.PowerEntry:
            return 2;
        default:
            return 1;
        }
    }

    function hints() {
        const adjust = {
            button: HintBar.LeftRight,
            //: What left and right do on the volume.
            label: qsTr("Adjust")
        };
        const adjusts = isLevel(focusedEntry) && level(focusedEntry) >= 0;
        if (shell.requestPending)
            return adjusts ? [adjust] : [];
        const back = {
            button: HintBar.Back,
            label: qsTr("Back")
        };
        if (adjusts || focusedEntry === Shell.ScreenRow)
            return [back, adjust];
        if (focusedEntry < 0 || isLevel(focusedEntry))
            return [back];
        return [back,
            {
                button: HintBar.Accept,
                label: focusedEntry === Shell.AirplaneEntry ? Strings.switches(shell.airplaneMode) : qsTr("Choose")
            }
        ];
    }

    onGoneChanged: {
        if (gone)
            dismissed();
    }
    onDismissed: entries.scroll = 0

    Binding {
        target: root
        property: "panelOpen"
        value: root.mapped
        when: !root.mapped || root.shell.screen === Shell.QuickAccess
        restoreMode: Binding.RestoreNone
    }

    FirstFinger {
        shell: root.shell
    }

    Metrics {
        id: metrics

        viewHeight: root.height
        uiScale: root.shell.uiScale
    }

    Rectangle {
        id: panel

        width: metrics.overlayPanelWidth
        height: parent.height
        anchors.right: parent.right
        anchors.rightMargin: root.panelOpen || Motion.reduced ? 0 : -metrics.panelSlide
        enabled: root.shell.screen === Shell.QuickAccess
        opacity: root.panelOpen ? 1 : 0
        color: Tokens.bgOverlay

        Behavior on anchors.rightMargin {
            enabled: !Motion.reduced

            SpringAnimation {
                spring: Tokens.panelSpring
                damping: Tokens.panelDamping
                epsilon: metrics.travelEpsilon
            }
        }
        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationBase
                easing.type: root.panelOpen ? Tokens.easingEnter : Tokens.easingExit
            }
        }

        // Behind the edge of the screen, for the spring to pass it.
        Rectangle {
            anchors.left: parent.right
            width: metrics.panelSlide
            height: parent.height
            color: parent.color
        }

        // The entries, which alone scroll.
        RowList {
            id: entries

            anchors.left: parent.left
            anchors.right: parent.right
            anchors.leftMargin: metrics.panelPaddingX
            anchors.rightMargin: metrics.panelPaddingX
            anchors.top: header.bottom
            anchors.bottom: parent.bottom
            anchors.bottomMargin: metrics.marginBottom + metrics.glyphSize
            metrics: metrics
            focusIndex: root.shell.menuFocus
            // The last entry stays clear of the hints.
            endRoom: metrics.panelFade + metrics.space4
            transform: Nudge {
                id: nudge

                metrics: metrics
            }

            Repeater {
                model: root.shell.menuEntries

                delegate: Item {
                    id: entry

                    required property int index
                    required property int modelData
                    readonly property bool isLevel: root.isLevel(modelData)
                    readonly property bool focused: index === root.shell.menuFocus && root.showsFocus

                    // The groups apart.
                    readonly property real gapAbove: index > 0 && root.group(modelData) !== root.group(root.shell.menuEntries[index - 1]) ? metrics.space4 : 0

                    y: entries.places[index]?.top ?? 0
                    width: entries.width
                    height: (isLevel ? levelRow : menuRow).implicitHeight

                    MenuRow {
                        id: menuRow

                        visible: !entry.isLevel
                        width: parent.width
                        metrics: metrics
                        text: root.label(entry.modelData)
                        icon: root.icon(entry.modelData)
                        value: entry.modelData === Shell.ScreenRow ? Strings.displayMode(root.shell.screenChoice) : ""
                        valueMaxWidth: metrics.panelValueMaxWidth
                        toggles: entry.modelData === Shell.AirplaneEntry
                        on: root.shell.airplaneMode
                        held: root.shell.requestPending
                        focused: entry.focused
                    }

                    LevelRow {
                        id: levelRow

                        visible: entry.isLevel
                        width: parent.width
                        metrics: metrics
                        icon: root.icon(entry.modelData)
                        level: root.level(entry.modelData)
                        muted: entry.modelData === Shell.VolumeRow && root.shell.muted
                        focused: entry.focused
                    }
                }
            }
        }

        Rectangle {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: header.bottom
            height: metrics.panelFade
            opacity: Math.min(1, entries.contentY / height)
            gradient: Gradient {
                GradientStop {
                    position: 0
                    color: Tokens.bgOverlay
                }
                GradientStop {
                    position: 1
                    color: Qt.alpha(Tokens.bgOverlay, 0)
                }
            }
        }

        // The status bar's right group, where the status bar shows it, then
        // the open game.
        Column {
            id: header

            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.leftMargin: metrics.panelPaddingX
            anchors.rightMargin: metrics.panelPaddingX
            anchors.topMargin: metrics.marginTop
            bottomPadding: metrics.space5
            spacing: metrics.space5

            Item {
                width: parent.width
                height: metrics.statusBarHeight

                StatusGroup {
                    anchors.right: parent.right
                    anchors.rightMargin: metrics.marginX - metrics.panelPaddingX
                    anchors.verticalCenter: parent.verticalCenter
                    shell: root.shell
                    metrics: metrics
                }
            }

            PanelTransferHeader {
                visible: root.installer.title !== undefined
                width: parent.width
                metrics: metrics
                transfer: root.installer
                captions: [qsTr("Installing")]
            }

            PanelGameHeader {
                visible: root.game >= 0
                width: parent.width
                shell: root.shell
                metrics: metrics
                game: root.game
                captions: root.shell.titleIsApp(root.game) ? [] : [
                    //: %1 is the total time a game has been played, such as "12 h 40 min".
                    qsTr("Played %1").arg(Strings.duration(root.shell.playedSeconds)),
                    //: %1 is how long a game has been played since it started, such as "47 min".
                    qsTr("Session %1").arg(Strings.duration(root.shell.sessionSeconds))
                ]
            }
        }

        HintBar {
            visible: root.takesFocus
            anchors.right: parent.right
            anchors.rightMargin: metrics.panelPaddingX
            metrics: metrics
            buttonLabels: root.shell.buttonLabels
            confirmsRight: root.shell.confirmsRight
            hints: root.hints()
        }
    }

    ConfirmDialog {
        id: confirmDialog

        shell: root.shell
        metrics: metrics
        kind: Shell.CloseDialog
        panelWidth: metrics.overlayPanelWidth
        dialog: root.shell.menuDialog
        focusIndex: root.shell.menuDialogFocus
        active: root.shell.screen === Shell.QuickAccess && !root.shell.systemLayerOpen
    }

    DiscMenu {
        id: discMenu

        shell: root.shell
        metrics: metrics
        panelWidth: metrics.overlayPanelWidth
    }

    LostControllers {
        id: lostControllers

        shell: root.shell
        metrics: metrics
        panelWidth: root.panelOpen ? metrics.overlayPanelWidth : 0
    }

    CriticalBattery {
        id: criticalBattery

        shell: root.shell
        metrics: metrics
        panelWidth: root.panelOpen ? metrics.overlayPanelWidth : 0
        here: (root.shell.screen === Shell.QuickAccess || root.shell.layersOverGame) && !root.shell.noControllerOpen
    }

    PowerMenu {
        id: powerMenu

        shell: root.shell
        metrics: metrics
        panelWidth: root.panelOpen ? metrics.overlayPanelWidth : 0
        here: root.shell.screen === Shell.QuickAccess || root.shell.layersOverGame
    }

    Connections {
        target: root.shell
        enabled: root.takesFocus

        function onBoundaryReached(direction) {
            nudge.play(direction);
        }
    }

    // The level keys act on the rows, whichever has the focus.
    Connections {
        target: root.shell
        enabled: root.shell.screen === Shell.QuickAccess

        function onLevelBoundaryReached(direction) {
            nudge.play(direction);
        }
    }
}
