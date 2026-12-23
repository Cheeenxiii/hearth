import QtQuick
import Hearth.Design
import Hearth.Shell

// Waits for a network to be found by its name, then joined.
DialogTemplate {
    id: root

    shown: shell.homeDialog === Shell.JoiningDialog
    hints: [
        {
            button: HintBar.Back,
            label: qsTr("Cancel")
        }
    ]

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        wrapMode: Text.Wrap
        text: {
            const name = root.shell.joinedNetwork;
            if (root.shell.looksForName)
                //: %1 is the name of a Wi-Fi network.
                return qsTr("Looking for %1").arg(name);
            //: %1 is the name of a Wi-Fi network.
            return qsTr("Connecting to %1").arg(name);
        }
    }

    Spinner {
        anchors.horizontalCenter: parent.horizontalCenter
        metrics: root.metrics
    }

    DialogButtons {
        width: parent.width
        metrics: root.metrics
        labels: [qsTr("Cancel")]
        focusIndex: root.active ? 0 : -1
    }
}
