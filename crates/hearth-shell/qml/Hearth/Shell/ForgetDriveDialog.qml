import QtQuick
import Hearth.Design
import Hearth.Shell

// Forgetting a drive for games that is not connected, over its page.
QuestionDialog {
    id: root

    readonly property var drive: shell.forgottenDrive

    shown: shell.homeDialog === Shell.ForgetDriveDialog
    focusIndex: shell.homeDialogFocus
    //: Makes the console forget a drive.
    confirmation: qsTr("Forget")

    DialogHeader {
        width: parent.width
        metrics: root.metrics
        //: %1 is the name of a drive, such as "Samsung T7".
        title: qsTr("Forget %1?").arg(Strings.driveName(root.drive))
        subtitle: Strings.size(root.drive?.size ?? 0)
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: qsTr("Its games will be removed from this console. Their saves are kept.")
    }
}
