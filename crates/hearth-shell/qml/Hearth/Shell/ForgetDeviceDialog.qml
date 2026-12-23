import QtQuick
import Hearth.Design
import Hearth.Shell

// Confirms that the console forgets a controller or a keyboard.
QuestionDialog {
    id: root

    // One of the shell's `devices`.
    required property var device
    property string name: ""

    // Kept while the dialog fades out after its page has closed.
    Binding on name {
        when: root.shown
        value: root.device?.name ?? ""
        restoreMode: Binding.RestoreNone
    }

    shown: shell.homeDialog === Shell.ForgetDeviceDialog
    focusIndex: shell.homeDialogFocus
    //: Makes the console forget a controller or a keyboard.
    confirmation: qsTr("Forget")

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        wrapMode: Text.Wrap
        //: %1 is the name of a controller or a keyboard.
        text: qsTr("Forget %1?").arg(root.name)
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: qsTr("It will need to be paired again to be used.")
    }
}
