import QtQuick
import Hearth.Design
import Hearth.Shell

// Removing a profile, over its page; the safe button is focused when it
// opens.
DialogTemplate {
    id: root

    shown: shell.homeDialog === Shell.RemoveProfileDialog
    hints: {
        const cancel = {
            button: HintBar.Back,
            label: qsTr("Cancel")
        };
        // A on Cancel reads the same as B.
        return shell.homeDialogFocus === 0 ? [cancel] : [cancel,
            {
                button: HintBar.Accept,
                label: qsTr("Remove")
            }
        ];
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        wrapMode: Text.Wrap
        text: qsTr("Remove %1?").arg(root.shell.chosenProfile.name)
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: qsTr("Its saves and play history will be deleted. This can't be undone.")
    }

    Row {
        id: buttons

        readonly property real buttonWidth: (width - spacing) / 2

        width: parent.width
        spacing: root.metrics.space3

        PillButton {
            width: buttons.buttonWidth
            metrics: root.metrics
            focused: root.shell.homeDialogFocus === 0
            text: qsTr("Cancel")
        }

        PillButton {
            width: buttons.buttonWidth
            metrics: root.metrics
            focused: root.shell.homeDialogFocus === 1
            text: qsTr("Remove")
        }
    }
}
