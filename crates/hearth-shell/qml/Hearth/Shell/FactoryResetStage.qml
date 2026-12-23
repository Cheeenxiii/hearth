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
        return shell.settingsPageFocus !== 1 ? [back] : [back,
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
        if (shell.updateEnd === Shell.ReadyToRestart)
            //: %1 is the version of the system that the update brings.
            return qsTr("Erases every game, profile, save, setting, controller pairing and known network, then restarts the console as new. The update to version %1 is kept.").arg(shell.updateVersion);
        const version = shell.consoleVersion;
        if (version === "")
            return qsTr("Erases every game, profile, save, setting, controller pairing and known network, then restarts the console as new.");
        //: %1 is the version of the system.
        return qsTr("Erases every game, profile, save, setting, controller pairing and known network, then restarts the console as new. The system stays on version %1.").arg(version);
    }

    Column {
        anchors.verticalCenter: parent.verticalCenter
        spacing: root.metrics.space3

        PillButton {
            width: root.metrics.buttonStackWidth
            metrics: root.metrics
            focused: root.showsFocus && root.shell.settingsPageFocus === 0
            text: qsTr("Back")
        }

        PillButton {
            width: root.metrics.buttonStackWidth
            metrics: root.metrics
            focused: root.showsFocus && root.shell.settingsPageFocus === 1
            text: root.erase
        }
    }
}
