import QtQuick
import Hearth.Design
import Hearth.Shell

// Removing a transfer that has received something, over its options.
QuestionDialog {
    id: root

    shown: shell.homeDialog === Shell.RemoveTransferDialog
    focusIndex: shell.homeDialogFocus
    confirmation: qsTr("Remove")

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        wrapMode: Text.Wrap
        //: %1 is the title of a game or an app being downloaded.
        text: qsTr("Stop adding %1?").arg(root.shell.optionTransfer.title ?? "")
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: qsTr("What was already copied is deleted.")
    }
}
