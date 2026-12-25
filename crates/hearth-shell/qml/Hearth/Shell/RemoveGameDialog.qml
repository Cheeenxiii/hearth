import QtQuick
import Hearth.Design
import Hearth.Shell

// Removing a game from the console, over its options, its details or the
// list of those that fill the storage.
QuestionDialog {
    id: root

    readonly property int game: shell.dialogTarget

    shown: shell.homeDialog === Shell.RemoveGameDialog
    focusIndex: shell.homeDialogFocus
    //: A button: removes the game from the console.
    confirmation: qsTr("Remove")

    DialogHeader {
        width: parent.width
        metrics: root.metrics
        //: %1 is the title of a game.
        title: qsTr("Remove %1?").arg(root.game >= 0 ? root.shell.titleName(root.game) : "")
        subtitle: root.game >= 0 ? Strings.size(root.shell.titleSize(root.game)) : ""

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
        text: root.shell.profiles.length > 1 ? qsTr("The game will be deleted from the console. Every player's save is kept and comes back if you import the game again.") : qsTr("The game will be deleted from the console. Its save is kept and comes back if you import the game again.")
    }
}
