import QtQuick
import Hearth.Design
import Hearth.Shell

// Confirms what the installation erases; the safe button is focused when it
// opens.
DialogTemplate {
    id: root

    // The name of the disk, as its row shows it.
    required property string disk
    readonly property string action: qsTr("Erase and install")

    shown: shell.homeDialog === Shell.InstallDialog
    hints: {
        const cancel = {
            button: HintBar.Back,
            label: qsTr("Cancel")
        };
        // A on Cancel reads the same as B.
        return shell.homeDialogFocus === 0 ? [cancel] : [cancel,
            {
                button: HintBar.Accept,
                label: action
            }
        ];
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        wrapMode: Text.Wrap
        //: %1 is the name of an internal drive of the console.
        text: qsTr("Erase %1?").arg(root.disk)
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: qsTr("Everything on it will be deleted. This can't be undone.")
    }

    DialogButtons {
        width: parent.width
        metrics: root.metrics
        labels: [qsTr("Cancel"), root.action]
        focusIndex: root.shell.homeDialogFocus
    }
}
