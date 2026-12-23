import QtQuick
import Hearth.Design
import Hearth.Shell

// Tells why a network could not be joined, and offers to try again.
DialogTemplate {
    id: root

    readonly property string reason: {
        switch (shell.joinError) {
        case Shell.JoinOutOfRange:
            return qsTr("The network is out of range or turned off.");
        case Shell.NameNotFound:
            return qsTr("No network with this name was found. Check the name and that the network is turned on.");
        case Shell.LessProtected:
            return qsTr("Only a less protected network with this name is in range. If the router was replaced, forget this network, then connect again.");
        case Shell.NoAddress:
            return qsTr("The network accepted the console, then didn't answer. Restarting the router may help.");
        default:
            return qsTr("The network refused the connection or stopped answering.");
        }
    }

    shown: shell.homeDialog === Shell.JoinFailedDialog
    hints: {
        const cancel = {
            button: HintBar.Back,
            label: Strings.cancel
        };
        // A on Cancel reads the same as B.
        return shell.homeDialogFocus === 1 ? [cancel] : [cancel,
            {
                button: HintBar.Accept,
                label: qsTr("Try again")
            }
        ];
    }

    Column {
        width: parent.width
        spacing: root.metrics.space3

        UiText {
            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Title
            wrapMode: Text.Wrap
            //: %1 is the name of a Wi-Fi network.
            text: qsTr("Couldn't connect to %1").arg(root.shell.joinedNetwork)
        }

        UiText {
            width: parent.width
            metrics: root.metrics
            color: Tokens.textSecondary
            wrapMode: Text.Wrap
            text: root.reason
        }
    }

    DialogButtons {
        width: parent.width
        metrics: root.metrics
        labels: [qsTr("Try again"), Strings.cancel]
        focusIndex: root.active ? root.shell.homeDialogFocus : -1
    }
}
