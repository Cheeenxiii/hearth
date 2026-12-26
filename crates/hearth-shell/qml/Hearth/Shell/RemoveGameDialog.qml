import QtQuick
import Hearth.Design
import Hearth.Shell

// Removing a game or an app from the console, over its options, its details
// or the list of those that fill the storage.
QuestionDialog {
    id: root

    readonly property int game: shell.dialogTarget
    readonly property bool manyPlayers: shell.profiles.length > 1

    shown: shell.homeDialog === Shell.RemoveGameDialog
    focusIndex: shell.homeDialogFocus
    //: A button: removes the game or the app from the console.
    confirmation: qsTr("Remove")

    DialogHeader {
        width: parent.width
        metrics: root.metrics
        //: %1 is the title of a game or an app.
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
        text: {
            if (root.shell.titleIsApp(root.game))
                return root.manyPlayers ? qsTr("The app will be deleted from the console. Every player's data is kept and comes back if you install the app again.") : qsTr("The app will be deleted from the console. Its data is kept and comes back if you install the app again.");
            return root.manyPlayers ? qsTr("The game will be deleted from the console. Every player's save is kept and comes back if you add the game again.") : qsTr("The game will be deleted from the console. Its save is kept and comes back if you add the game again.");
        }
    }
}
