pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The HOME menu, a panel from the left over any screen. The compositor
// dims what is under it; the window is transparent elsewhere.
Item {
    id: root

    required property ShellController shell
    // Set by the host when it maps the window, and cleared when the menu
    // must go; the panel then fades out and `dismissed` follows.
    property bool mapped: false
    // How dark the compositor makes the outputs under the window.
    readonly property real dim: Tokens.scrimLight.a
    readonly property bool takesFocus: shell.screen === Shell.HomeMenu && shell.menuDialog === Shell.NoDialog
    readonly property bool screenFocused: shell.menuEntries[shell.menuFocus] === Shell.ScreenRow
    readonly property int game: shell.suspendedGame
    readonly property string gameName: game >= 0 ? shell.titleName(game) : ""

    signal dismissed

    function icon(entry) {
        switch (entry) {
        case Shell.Resume:
            return "play";
        case Shell.ReturnHome:
            return "house";
        case Shell.CloseGame:
            return "x";
        case Shell.ScreenRow:
            return "monitor";
        default:
            return "";
        }
    }

    function label(entry) {
        switch (entry) {
        case Shell.Resume:
            return qsTr("Resume");
        case Shell.ReturnHome:
            return qsTr("Home");
        case Shell.CloseGame:
            return qsTr("Close game");
        case Shell.ScreenRow:
            return qsTr("Screen");
        default:
            return "";
        }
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
        x: root.mapped ? 0 : -metrics.panelSlide
        opacity: root.mapped ? 1 : 0
        color: Tokens.bgOverlay

        Behavior on x {
            NumberAnimation {
                duration: Tokens.durationBase
                easing.type: root.mapped ? Tokens.easingEnter : Tokens.easingExit
            }
        }
        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationBase
                easing.type: root.mapped ? Tokens.easingEnter : Tokens.easingExit
                onRunningChanged: {
                    if (!running && !root.mapped)
                        root.dismissed();
                }
            }
        }

        Column {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.leftMargin: metrics.panelPaddingX
            anchors.rightMargin: metrics.panelPaddingX
            anchors.topMargin: metrics.panelPaddingY
            spacing: metrics.space5

            // The open game.
            Row {
                visible: root.game >= 0
                spacing: metrics.space4

                GameTile {
                    width: metrics.panelArt
                    height: metrics.panelArt
                    metrics: metrics
                    name: root.gameName
                    hue: root.game >= 0 ? root.shell.titleHue(root.game) : 0
                    cover: root.game >= 0 ? root.shell.titleCover(root.game) : ""
                    showsTitle: false
                }

                UiText {
                    anchors.verticalCenter: parent.verticalCenter
                    width: panel.width - 2 * metrics.panelPaddingX - metrics.panelArt - parent.spacing
                    metrics: metrics
                    textStyle: UiText.Heading
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                    text: root.gameName
                }
            }

            // Without a game: the date only, since the status bar shows the
            // time.
            UiText {
                visible: root.game < 0
                width: parent.width
                metrics: metrics
                textStyle: UiText.Heading
                font.features: {
                    "pnum": 1
                }
                wrapMode: Text.Wrap
                text: WallClock.date
            }

            Column {
                id: entries

                width: parent.width
                transform: Nudge {
                    id: nudge

                    metrics: metrics
                }

                Repeater {
                    model: root.shell.menuEntries

                    delegate: MenuRow {
                        required property int index
                        required property int modelData

                        width: entries.width
                        metrics: metrics
                        text: root.label(modelData)
                        icon: root.icon(modelData)
                        value: modelData === Shell.ScreenRow ? Strings.displayMode(root.shell.screenChoice) : ""
                        // Only the topmost layer shows focus.
                        focused: index === root.shell.menuFocus && root.shell.menuDialog === Shell.NoDialog
                    }
                }
            }
        }

        DisplayModeIcon {
            anchors.left: parent.left
            anchors.leftMargin: metrics.panelPaddingX
            anchors.verticalCenter: hints.verticalCenter
            metrics: metrics
            mode: root.shell.displayMode
        }

        HintBar {
            id: hints

            visible: root.takesFocus
            anchors.right: parent.right
            anchors.rightMargin: metrics.panelPaddingX
            metrics: metrics
            buttonLabels: root.shell.buttonLabels
            hints: {
                const back = {
                    button: HintBar.Back,
                    label: root.shell.menuOverGame ? qsTr("Resume") : qsTr("Close")
                };
                const select = {
                    button: HintBar.Accept,
                    label: qsTr("Select")
                };
                const adjust = {
                    button: HintBar.LeftRight,
                    label: qsTr("Adjust")
                };
                if (root.shell.menuFocus < 0)
                    return [back];
                return root.screenFocused ? [back, adjust] : [back, select];
            }
        }
    }

    ConfirmDialog {
        shell: root.shell
        metrics: metrics
        kind: Shell.CloseDialog
        panelWidth: metrics.overlayPanelWidth
        dialog: root.shell.menuDialog
        focusIndex: root.shell.menuDialogFocus
        active: root.shell.screen === Shell.HomeMenu
    }

    Connections {
        target: root.shell
        enabled: root.takesFocus

        function onBoundaryReached(direction) {
            nudge.play(direction);
        }
    }
}
