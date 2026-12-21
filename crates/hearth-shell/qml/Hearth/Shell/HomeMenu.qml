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
    readonly property bool takesFocus: shell.screen === Shell.HomeMenu && shell.menuDialog === Shell.NoDialog
    readonly property int game: shell.suspendedGame
    readonly property string gameName: game >= 0 ? shell.titleName(game) : ""

    signal dismissed

    function label(entry) {
        switch (entry) {
        case Shell.Resume:
            return qsTr("Resume");
        case Shell.ReturnHome:
            return qsTr("Home");
        case Shell.CloseGame:
            return qsTr("Close game");
        default:
            return "";
        }
    }

    Metrics {
        id: metrics

        viewHeight: root.height
        // The "Interface size" setting, Standard until settings exist.
        uiScale: 1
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
            anchors.leftMargin: metrics.marginX
            anchors.rightMargin: metrics.marginX
            anchors.topMargin: metrics.marginTop
            spacing: metrics.space5

            // The open game.
            Row {
                visible: root.game >= 0
                spacing: metrics.space4

                GameTile {
                    width: metrics.dialogArt
                    height: metrics.dialogArt
                    metrics: metrics
                    name: root.gameName
                    hue: root.game >= 0 ? root.shell.titleHue(root.game) : 0
                    cover: root.game >= 0 ? root.shell.titleCover(root.game) : ""
                    showsTitle: false
                }

                UiText {
                    anchors.verticalCenter: parent.verticalCenter
                    width: panel.width - 2 * metrics.marginX - metrics.dialogArt - parent.spacing
                    metrics: metrics
                    textStyle: UiText.Heading
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                    text: root.gameName
                }
            }

            // Without a game: the time and the date.
            Column {
                visible: root.game < 0

                Clock {
                    metrics: metrics
                    font.pixelSize: metrics.titleSize
                }

                UiText {
                    id: date

                    function today() {
                        return new Date().toLocaleDateString(Qt.locale(), Locale.LongFormat);
                    }

                    metrics: metrics
                    textStyle: UiText.Caption
                    color: Tokens.textSecondary
                    text: today()

                    Timer {
                        interval: 60000
                        repeat: true
                        running: root.mapped
                        onTriggered: date.text = date.today()
                    }
                }
            }

            Column {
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

                        width: parent.width
                        metrics: metrics
                        text: root.label(modelData)
                        focused: index === root.shell.menuFocus
                        danger: modelData === Shell.CloseGame
                    }
                }
            }
        }

        Clock {
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.rightMargin: metrics.marginX
            anchors.bottomMargin: metrics.marginBottom
            metrics: metrics
        }
    }

    HintBar {
        visible: root.takesFocus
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
            return root.shell.menuFocus >= 0 ? [back, select] : [back];
        }
    }

    ConfirmDialog {
        shell: root.shell
        metrics: metrics
        kind: Shell.CloseDialog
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
