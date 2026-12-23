import QtQuick
import Hearth.Design
import Hearth.Shell

// Asks whether the device being paired shows the same code as the console.
QuestionDialog {
    id: root

    shown: shell.homeDialog === Shell.CompareCodeDialog
    focusIndex: shell.homeDialogFocus
    //: Connects a Bluetooth device for the first time.
    confirmation: qsTr("Pair")

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        wrapMode: Text.Wrap
        //: %1 is the name of a controller or a keyboard.
        text: qsTr("Pair with %1?").arg(root.shell.codedDevice)
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        //: %1 is the name of a controller or a keyboard, %2 a code of six digits.
        text: qsTr("Check that %1 shows %2.").arg(root.shell.codedDevice).arg(root.shell.pairingCode)
    }
}
