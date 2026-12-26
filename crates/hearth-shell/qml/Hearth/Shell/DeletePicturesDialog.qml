import QtQuick
import Hearth.Design
import Hearth.Shell

// Deleting pictures of the album, over it.
QuestionDialog {
    id: root

    shown: shell.homeDialog === Shell.DeletePicturesDialog
    focusIndex: shell.homeDialogFocus
    //: A button: deletes the pictures.
    confirmation: qsTr("Delete")

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        wrapMode: Text.Wrap
        text: root.shell.albumTargets === 1 ? qsTr("Delete this picture?") : qsTr("Delete %Ln pictures?", "", root.shell.albumTargets)
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: root.shell.albumTargets === 1 ? qsTr("It can't be recovered.") : qsTr("They can't be recovered.")
    }
}
