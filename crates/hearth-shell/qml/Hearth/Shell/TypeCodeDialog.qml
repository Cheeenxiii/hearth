import QtQuick
import Hearth.Design
import Hearth.Shell

// Shows the code to type on the keyboard being paired, until it is typed.
DialogTemplate {
    id: root

    shown: shell.homeDialog === Shell.TypeCodeDialog
    hints: [
        {
            button: HintBar.Back,
            label: Strings.cancel
        }
    ]

    Column {
        width: parent.width
        spacing: root.metrics.space3

        UiText {
            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Title
            wrapMode: Text.Wrap
            //: %1 is the name of a keyboard.
            text: qsTr("Pair with %1").arg(root.shell.codedDevice)
        }

        UiText {
            width: parent.width
            metrics: root.metrics
            color: Tokens.textSecondary
            wrapMode: Text.Wrap
            //: %1 is a code of digits.
            text: qsTr("Type %1 on the keyboard, then press Enter.").arg(root.shell.pairingCode)
        }
    }

    DialogButtons {
        width: parent.width
        metrics: root.metrics
        labels: [Strings.cancel]
        focusIndex: root.active ? 0 : -1
    }
}
