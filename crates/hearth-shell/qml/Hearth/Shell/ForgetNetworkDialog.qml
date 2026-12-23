import QtQuick
import Hearth.Design
import Hearth.Shell

// Confirms that the console forgets a network.
DialogTemplate {
    id: root

    // One of the shell's `networks`.
    required property var network
    property string name: ""
    property bool secured: false

    // Kept while the dialog fades out after its page has closed.
    Binding on name {
        when: root.shown
        value: root.network?.name ?? ""
        restoreMode: Binding.RestoreNone
    }

    Binding on secured {
        when: root.shown
        value: root.network?.secured ?? false
        restoreMode: Binding.RestoreNone
    }

    shown: shell.homeDialog === Shell.ForgetNetworkDialog
    hints: {
        const cancel = {
            button: HintBar.Back,
            label: qsTr("Cancel")
        };
        // A on Cancel reads the same as B.
        return shell.homeDialogFocus === 0 ? [cancel] : [cancel,
            {
                button: HintBar.Accept,
                //: Makes the console forget a network.
                label: qsTr("Forget")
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
            text: qsTr("Forget %1?").arg(root.name)
        }

        UiText {
            width: parent.width
            metrics: root.metrics
            color: Tokens.textSecondary
            wrapMode: Text.Wrap
            text: root.secured ? qsTr("The console will need its password to join it again.") : qsTr("The console won't join it by itself any more.")
        }
    }

    DialogButtons {
        width: parent.width
        metrics: root.metrics
        labels: [qsTr("Cancel"), qsTr("Forget")]
        focusIndex: root.active ? root.shell.homeDialogFocus : -1
    }
}
