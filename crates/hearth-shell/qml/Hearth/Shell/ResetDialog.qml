import QtQuick
import Hearth.Design
import Hearth.Shell

// Confirms the factory reset, and holds its buttons until the console restarts.
DialogTemplate {
    id: root

    // The Shell.Dialog of the window.
    required property int dialog
    // 0 for Cancel, 1 for Erase.
    required property int focusIndex
    readonly property string loss: {
        const games = shell.rowCount();
        if (games === 0)
            return qsTr("Saves and settings will be deleted. This can't be undone.");
        return games === 1 ? qsTr("1 game and its saves will be deleted. This can't be undone.") : qsTr("%1 games and their saves will be deleted. This can't be undone.").arg(games);
    }

    shown: dialog === Shell.EraseDialog
    hints: {
        if (shell.requestPending)
            return [];
        const leave = {
            button: HintBar.Back,
            label: qsTr("Cancel")
        };
        // A on Cancel reads the same as B.
        return focusIndex === 0 ? [leave] : [leave,
            {
                button: HintBar.Accept,
                label: qsTr("Erase")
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
            text: qsTr("Erase everything?")
        }

        UiText {
            width: parent.width
            metrics: root.metrics
            color: Tokens.textSecondary
            wrapMode: Text.Wrap
            text: root.loss
        }
    }

    DialogButtons {
        width: parent.width
        metrics: root.metrics
        labels: [qsTr("Cancel"), qsTr("Erase")]
        focusIndex: root.focusIndex
        held: root.shell.requestPending
        lastHeld: root.shell.writing
    }
}
