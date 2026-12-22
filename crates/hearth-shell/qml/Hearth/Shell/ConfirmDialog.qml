import QtQuick
import Hearth.Design
import Hearth.Shell

// Closing a game: to play another one, or from its options or the HOME menu.
// The safe button comes first and is focused when it opens.
DialogTemplate {
    id: root

    // The Shell.Dialog this window shows, and the one it has now.
    required property int kind
    required property int dialog
    // 0 for the safe button, 1 for the other.
    required property int focusIndex
    readonly property int game: shell.sessionGame
    readonly property string gameName: game >= 0 ? shell.titleName(game) : ""
    //: A button: closes the open game, to play another.
    readonly property string confirmation: kind === Shell.SwitchDialog ? qsTr("Close and play") : qsTr("Close")

    shown: dialog === kind
    hints: {
        const cancel = {
            button: HintBar.Back,
            label: qsTr("Cancel")
        };
        // A on Cancel reads the same as B.
        return focusIndex === 0 ? [cancel] : [cancel,
            {
                button: HintBar.Accept,
                label: confirmation
            }
        ];
    }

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
                //: %1 is the title of the open game.
                text: qsTr("Close %1?").arg(root.gameName)
            }

            UiText {
                width: parent.width
                visible: root.kind === Shell.SwitchDialog
                metrics: root.metrics
                textStyle: UiText.Label
                color: Tokens.textSecondary
                elide: Text.ElideRight
                //: Why the open game must close: %1 is the title of the other game.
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
        text: Strings.lostByClosing(root.shell.saveError, root.gameName)
    }

    // From the body's x across the content width, shared by the two buttons
    // (templates.md, T6).
    Row {
        id: buttons

        readonly property real buttonWidth: (width - spacing) / 2

        width: parent.width
        spacing: root.metrics.space3

        PillButton {
            width: buttons.buttonWidth
            metrics: root.metrics
            focused: root.active && root.focusIndex === 0
            text: qsTr("Cancel")
        }

        PillButton {
            width: buttons.buttonWidth
            metrics: root.metrics
            focused: root.active && root.focusIndex === 1
            text: root.confirmation
        }
    }
}
