import QtQuick
import Hearth.Design
import Hearth.Shell

// Stopping an import, over its screen.
QuestionDialog {
    id: root

    shown: shell.homeDialog === Shell.StopImportDialog
    focusIndex: shell.homeDialogFocus
    //: A button: stops the import.
    confirmation: qsTr("Stop")

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        wrapMode: Text.Wrap
        text: qsTr("Stop importing?")
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: qsTr("Games already copied stay on the console.")
    }
}
