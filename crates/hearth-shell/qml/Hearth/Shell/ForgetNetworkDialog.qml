import QtQuick
import Hearth.Design
import Hearth.Shell

// Confirms that the console forgets a network.
QuestionDialog {
    id: root

    // One of the shell's `networks`.
    required property var network

    shown: shell.homeDialog === Shell.ForgetNetworkDialog
    focusIndex: shell.homeDialogFocus
    //: Makes the console forget a network.
    confirmation: qsTr("Forget")

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        wrapMode: Text.Wrap
        //: %1 is the name of a Wi-Fi network.
        text: qsTr("Forget %1?").arg(root.network?.name ?? "")
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: root.network?.secured ? qsTr("The console will need its password to join it again.") : qsTr("The console won't join it by itself any more.")
    }
}
