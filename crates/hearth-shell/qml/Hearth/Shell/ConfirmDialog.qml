import QtQuick
import Hearth.Design
import Hearth.Shell

// Closing a game, to play another one or from its options or the HOME menu, or
// removing one. The safe button comes first and is focused when it opens.
DialogTemplate {
    id: root

    // The Shell.Dialog this window shows, and the one it has now.
    required property int kind
    required property int dialog
    // 0 for the safe button, 1 for the other.
    required property int focusIndex
    readonly property bool removes: kind === Shell.RemoveDialog
    readonly property int game: removes ? shell.optionsGame : shell.sessionGame
    readonly property string gameName: game >= 0 ? shell.titleName(game) : ""
    readonly property string confirmation: {
        switch (kind) {
        case Shell.SwitchDialog:
            return qsTr("Close and play");
        case Shell.RemoveDialog:
            return qsTr("Remove");
        default:
            return qsTr("Close");
        }
    }
    // Under the title; empty for none.
    readonly property string subtitle: {
        if (removes)
            return Strings.size(shell.optionTitle.size ?? 0);
        return shell.dialogTarget >= 0 ? qsTr("To play %1").arg(shell.titleName(shell.dialogTarget)) : "";
    }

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
                text: (root.removes ? qsTr("Remove %1?") : qsTr("Close %1?")).arg(root.gameName)
            }

            UiText {
                width: parent.width
                visible: root.kind !== Shell.CloseDialog
                metrics: root.metrics
                textStyle: UiText.Label
                color: Tokens.textSecondary
                elide: Text.ElideRight
                text: root.subtitle
            }
        }
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Body
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: root.removes ? qsTr("The game will be deleted from the console. Its save is kept and comes back if you import the game again.") : qsTr("Progress since the game's last save will be lost.")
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
            focused: root.focusIndex === 0
            text: qsTr("Cancel")
        }

        PillButton {
            width: buttons.buttonWidth
            metrics: root.metrics
            focused: root.focusIndex === 1
            text: root.confirmation
        }
    }
}
