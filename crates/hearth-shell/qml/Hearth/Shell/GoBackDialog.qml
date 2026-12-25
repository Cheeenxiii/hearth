import QtQuick
import Hearth.Design
import Hearth.Shell

// Giving a game the files of its previous version, over what was added to it.
QuestionDialog {
    id: root

    readonly property int game: shell.dialogTarget
    readonly property bool manyPlayers: shell.profiles.length > 1

    shown: shell.homeDialog === Shell.GoBackDialog
    focusIndex: shell.homeDialogFocus
    //: A button: gives a game back the files of its previous version.
    confirmation: qsTr("Go back")

    DialogHeader {
        width: parent.width
        metrics: root.metrics
        title: qsTr("Go back to the previous version?")
        subtitle: {
            const name = root.game >= 0 ? root.shell.titleName(root.game) : "";
            //: %1 is the title of a game, and %2 its version.
            return root.shell.previousVersion !== "" ? qsTr("%1 · version %2").arg(name).arg(root.shell.previousVersion) : name;
        }

        GamePicture {
            width: root.metrics.dialogArt
            radius: root.metrics.radiusMedium
            metrics: root.metrics
            shell: root.shell
            game: root.game
        }
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: root.manyPlayers ? qsTr("What was added last is taken out of the game. Every player's save is kept, but one made since then may only open once it is added again.") : qsTr("What was added last is taken out of the game. Your save is kept, but if you played since then, it may only open once it is added again.")
    }
}
