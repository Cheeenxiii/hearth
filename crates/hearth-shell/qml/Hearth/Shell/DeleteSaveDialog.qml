import QtQuick
import Hearth.Design
import Hearth.Shell

// Deleting a save whose game is not on the console; the safe button is
// focused when it opens.
DialogTemplate {
    id: root

    readonly property string owner: Strings.player(shell.dialogSave.owner, shell.dialogSave.ownerNumber)

    shown: shell.homeDialog === Shell.DeleteSaveDialog
    hints: {
        const cancel = {
            button: HintBar.Back,
            label: qsTr("Cancel")
        };
        // A on Cancel reads the same as B.
        return shell.homeDialogFocus === 0 ? [cancel] : [cancel,
            {
                button: HintBar.Accept,
                label: qsTr("Delete")
            }
        ];
    }

    DialogGame {
        width: parent.width
        metrics: root.metrics
        name: root.shell.dialogSave.title
        hue: root.shell.dialogSave.hue
        //: %1 is the title of a game.
        question: root.shell.dialogSave.title !== "" ? qsTr("Delete the save of %1?").arg(root.shell.dialogSave.title) : qsTr("Delete the save of an unknown game?")
        //: %1 is the name of a player.
        detail: root.owner !== "" ? qsTr("Saved by %1").arg(root.owner) : ""
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: qsTr("It can't be recovered.")
    }

    DialogButtons {
        width: parent.width
        metrics: root.metrics
        labels: [qsTr("Cancel"), qsTr("Delete")]
        focusIndex: root.shell.homeDialogFocus
    }
}
