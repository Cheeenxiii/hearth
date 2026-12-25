import QtQuick
import Hearth.Design
import Hearth.Shell

// Erasing a disk to keep games on it, over Settings.
QuestionDialog {
    id: root

    readonly property var drive: shell.askedDisk

    shown: shell.homeDialog === Shell.PrepareDriveDialog
    focusIndex: shell.homeDialogFocus
    //: A button: erases a drive.
    confirmation: qsTr("Erase")

    DialogHeader {
        width: parent.width
        metrics: root.metrics
        //: %1 is the name of a drive, such as "Samsung T7".
        title: qsTr("Erase %1 to keep games on it?").arg(Strings.driveName(root.drive))
        subtitle: Strings.size(root.drive?.size ?? 0)
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: root.drive.foreign ? qsTr("It holds games that this console doesn't know. Everything on it will be erased.") : qsTr("Everything on it will be erased.")
    }
}
