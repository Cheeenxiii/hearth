import QtQuick
import Hearth.Design
import Hearth.Shell

// Deleting the previous version of a game, over what was added to it.
QuestionDialog {
    id: root

    readonly property int game: shell.dialogTarget

    shown: shell.homeDialog === Shell.DeletePreviousDialog
    focusIndex: shell.homeDialogFocus
    //: A button: deletes the previous version of a game.
    confirmation: qsTr("Delete")

    DialogHeader {
        width: parent.width
        metrics: root.metrics
        title: qsTr("Delete the previous version?")
        subtitle: root.game >= 0 ? root.shell.titleName(root.game) : ""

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
        //: %1 is a size, such as "1.3 GB".
        text: qsTr("The game stays as it is, but you can't go back any more. This frees %1.").arg(Strings.size(root.shell.previousBytes))
    }
}
