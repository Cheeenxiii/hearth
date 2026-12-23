import QtQuick
import Hearth.Design
import Hearth.Shell

// Confirms what the installation erases; the safe button is focused when it
// opens.
DialogTemplate {
    id: root

    // The model and the size of the disk.
    required property string disk
    // Kept while the dialog fades out.
    property string asked
    readonly property string action: qsTr("Erase and install")

    Binding on asked {
        when: root.shown
        value: root.disk
        restoreMode: Binding.RestoreNone
    }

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
        //: %1 is an internal drive of the console: its name and its size.
        text: qsTr("Erase %1?").arg(root.asked)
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
