import QtQuick
import Hearth.Design
import Hearth.Shell

// Settings > System > Factory reset: what it erases, before the dialog that
// confirms it.
StageTemplate {
    id: root

    readonly property string erase: qsTr("Erase everything")
    readonly property var hints: {
        const back = {
            button: HintBar.Back,
            label: qsTr("Back")
        };
        // A on Back reads the same as B.
        return shell.stageFocus !== 1 ? [back] : [back,
            {
                button: HintBar.Accept,
                label: erase
            }
        ];
    }
    // Whether the focused button is drawn focused.
    required property bool showsFocus

    title: qsTr("Factory reset")
    body: {
        const erased = qsTr("Erases every game, save, setting and controller pairing, then restarts the console as new.");
        if (shell.updateEnd === Shell.ReadyToRestart)
            return qsTr("%1 The update to version %2 is kept.").arg(erased).arg(shell.updateVersion);
        return shell.consoleVersion === "" ? erased : qsTr("%1 The system stays on version %2.").arg(erased).arg(shell.consoleVersion);
    }

    Column {
        anchors.verticalCenter: parent.verticalCenter
        spacing: root.metrics.space3

        PillButton {
            width: root.metrics.buttonStackWidth
            metrics: root.metrics
            focused: root.showsFocus && root.shell.stageFocus === 0
            text: qsTr("Back")
        }

        PillButton {
            width: root.metrics.buttonStackWidth
            metrics: root.metrics
            focused: root.showsFocus && root.shell.stageFocus === 1
            text: root.erase
        }
    }
}
