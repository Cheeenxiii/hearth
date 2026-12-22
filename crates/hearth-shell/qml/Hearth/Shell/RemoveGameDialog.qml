import QtQuick
import Hearth.Design
import Hearth.Shell

// Removing a game from the console; the safe button is focused when it opens.
DialogTemplate {
    id: root

    readonly property int game: shell.dialogTarget
    readonly property string gameName: game >= 0 ? shell.titleName(game) : ""

    shown: shell.homeDialog === Shell.RemoveGameDialog
    hints: {
        const cancel = {
            button: HintBar.Back,
            label: qsTr("Cancel")
        };
        // A on Cancel reads the same as B.
        return shell.homeDialogFocus === 0 ? [cancel] : [cancel,
            {
                button: HintBar.Accept,
                label: qsTr("Remove")
            }
        ];
    }

    DialogGame {
        width: parent.width
        metrics: root.metrics
        name: root.gameName
        hue: root.game >= 0 ? root.shell.titleHue(root.game) : 0
        cover: root.game >= 0 ? root.shell.titleCover(root.game) : ""
        //: %1 is the title of a game.
        question: qsTr("Remove %1?").arg(root.gameName)
        detail: root.game >= 0 ? Strings.size(root.shell.titleBytes(root.game)) : ""
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: qsTr("The game will be deleted from the console. Its save is kept and comes back if you import the game again.")
    }

    DialogButtons {
        width: parent.width
        metrics: root.metrics
        labels: [qsTr("Cancel"), qsTr("Remove")]
        focusIndex: root.shell.homeDialogFocus
    }
}
