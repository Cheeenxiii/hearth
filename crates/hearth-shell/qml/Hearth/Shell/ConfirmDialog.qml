import QtQuick
import Hearth.Design
import Hearth.Shell

// Closing a game, over a scrim: to play another one (over home) or from the
// HOME menu. The safe button comes first and is focused when it opens.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // The Shell.Dialog this window shows, and the one it has now.
    required property int kind
    required property int dialog
    // 0 for the safe button, 1 for the other.
    required property int focusIndex
    // Whether the dialog is the topmost layer, which has the focus.
    property bool active: false
    // Width of the panel the dialog opens over, if any: the dialog centres on
    // the part of the output beside it, or on the whole output when that part
    // is too narrow.
    property real panelWidth: 0
    readonly property bool fitsBesidePanel: width - panelWidth >= metrics.dialogWidth + 2 * metrics.space4
    readonly property bool shown: dialog === kind
    readonly property int game: shell.sessionGame
    readonly property string gameName: game >= 0 ? shell.titleName(game) : ""

    anchors.fill: parent
    opacity: shown ? 1 : 0
    visible: opacity > 0

    Behavior on opacity {
        NumberAnimation {
            duration: Tokens.durationBase
            easing.type: root.shown ? Tokens.easingEnter : Tokens.easingExit
        }
    }

    Rectangle {
        anchors.fill: parent
        color: Tokens.scrim
    }

    Rectangle {
        id: card

        anchors.centerIn: parent
        anchors.horizontalCenterOffset: root.fitsBesidePanel ? root.panelWidth / 2 : 0
        width: root.metrics.dialogWidth
        height: content.implicitHeight + 2 * root.metrics.space6
        radius: root.metrics.radiusDialog
        color: Tokens.bgElevated
        transform: Nudge {
            id: nudge

            metrics: root.metrics
        }

        Column {
            id: content

            anchors.fill: parent
            anchors.margins: root.metrics.space6
            spacing: root.metrics.space5

            Row {
                width: parent.width
                spacing: root.metrics.space4

                GameTile {
                    width: root.metrics.dialogArt
                    height: root.metrics.dialogArt
                    radius: root.metrics.radiusMedium
                    metrics: root.metrics
                    name: root.gameName
                    hue: root.game >= 0 ? root.shell.titleHue(root.game) : 0
                    cover: root.game >= 0 ? root.shell.titleCover(root.game) : ""
                    showsTitle: false
                }

                Column {
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - root.metrics.dialogArt - parent.spacing

                    UiText {
                        width: parent.width
                        metrics: root.metrics
                        textStyle: UiText.Title
                        wrapMode: Text.Wrap
                        maximumLineCount: 2
                        elide: Text.ElideRight
                        text: qsTr("Close %1?").arg(root.gameName)
                    }

                    UiText {
                        width: parent.width
                        visible: root.kind === Shell.SwitchDialog
                        metrics: root.metrics
                        textStyle: UiText.Label
                        color: Tokens.textSecondary
                        elide: Text.ElideRight
                        text: root.shell.dialogTarget >= 0 ? qsTr("To play %1").arg(root.shell.titleName(root.shell.dialogTarget)) : ""
                    }
                }
            }

            UiText {
                width: parent.width
                metrics: root.metrics
                textStyle: UiText.Body
                color: Tokens.textSecondary
                wrapMode: Text.Wrap
                text: qsTr("Progress since the game's last save will be lost.")
            }

            // From the body's x across the content width, shared by the two
            // buttons (templates.md, T6).
            Row {
                id: buttons

                readonly property real buttonWidth: (width - spacing) / 2

                width: parent.width
                spacing: root.metrics.space3

                PillButton {
                    width: buttons.buttonWidth
                    metrics: root.metrics
                    focused: root.focusIndex === 0
                    text: qsTr("Cancel")
                }

                PillButton {
                    width: buttons.buttonWidth
                    metrics: root.metrics
                    focused: root.focusIndex === 1
                    text: root.kind === Shell.SwitchDialog ? qsTr("Close and play") : qsTr("Close")
                }
            }
        }
    }

    HintBar {
        visible: root.active
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        metrics: root.metrics
        buttonLabels: root.shell.buttonLabels
        hints: [
            {
                button: HintBar.Back,
                label: qsTr("Cancel")
            },
            {
                button: HintBar.Accept,
                label: qsTr("Select")
            }
        ]
    }

    Connections {
        target: root.shell
        enabled: root.shown && root.active

        function onBoundaryReached(direction) {
            nudge.play(direction);
        }
    }
}
