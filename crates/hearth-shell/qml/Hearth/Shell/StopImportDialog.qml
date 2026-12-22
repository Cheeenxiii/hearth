import QtQuick
import Hearth.Design
import Hearth.Shell

// Stopping an import, over its screen; the safe button is focused when it
// opens.
DialogTemplate {
    id: root

    shown: shell.homeDialog === Shell.StopImportDialog
    hints: {
        const cancel = {
            button: HintBar.Back,
            label: qsTr("Cancel")
        };
        // A on Cancel reads the same as B.
        return shell.homeDialogFocus === 0 ? [cancel] : [cancel,
            {
                button: HintBar.Accept,
                //: Stops the import.
                label: qsTr("Stop")
            }
        ];
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        wrapMode: Text.Wrap
        text: qsTr("Stop importing?")
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: qsTr("Games already copied stay on the console.")
    }

    Row {
        id: buttons

        readonly property real buttonWidth: (width - spacing) / 2

        width: parent.width
        spacing: root.metrics.space3

        PillButton {
            width: buttons.buttonWidth
            metrics: root.metrics
            focused: root.active && root.shell.homeDialogFocus === 0
            text: qsTr("Cancel")
        }

        PillButton {
            width: buttons.buttonWidth
            metrics: root.metrics
            focused: root.active && root.shell.homeDialogFocus === 1
            //: Stops the import.
            text: qsTr("Stop")
        }
    }
}
