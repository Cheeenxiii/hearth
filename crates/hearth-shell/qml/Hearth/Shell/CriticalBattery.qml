import QtQuick
import Hearth.Design
import Hearth.Shell

// The battery is almost empty: the console sleeps, or powers off, at the end
// of the count, unless the charger is connected or the player goes on. During
// a write, which nothing may cut short, there is no count.
SystemDialog {
    id: root

    // Whether this window is the one the dialog opens in.
    required property bool here
    readonly property bool writes: shell.criticalRequest < 0
    readonly property bool sleeps: shell.criticalRequest === Shell.Sleep
    readonly property bool overApp: shell.criticalOverGame && shell.titleIsApp(shell.suspendedGame)
    readonly property bool overInstaller: shell.criticalOverGame && shell.sessionInstaller.title !== undefined
    readonly property list<string> buttons: {
        if (writes)
            //: A button: closes the dialog of a battery almost empty.
            return [qsTr("OK")];
        //: A button: goes back to the game paused under the dialog.
        const dismiss = shell.criticalOverGame && !overApp && !overInstaller ? qsTr("Keep playing") : Strings.cancel;
        return sleeps ? [qsTr("Sleep"), dismiss] : [dismiss, qsTr("Power off")];
    }

    function body() {
        if (writes)
            return qsTr("Connect the charger now.");
        const seconds = shell.criticalSeconds;
        if (sleeps && overApp)
            //: %1 is a number of seconds, which counts down from 60.
            return qsTr("The app is paused. Connect the charger, or the console will sleep in %1 s.").arg(seconds);
        if (sleeps && shell.criticalOverGame)
            //: %1 is a number of seconds, which counts down from 60.
            return qsTr("The game is paused. Connect the charger, or the console will sleep in %1 s.").arg(seconds);
        if (sleeps)
            //: %1 is a number of seconds, which counts down from 60.
            return qsTr("Connect the charger, or the console will sleep in %1 s.").arg(seconds);
        if (overApp)
            //: %1 is a number of seconds, which counts down from 60.
            return qsTr("The app is paused. Connect the charger, or the console will power off in %1 s.").arg(seconds);
        if (overInstaller)
            //: %1 is a number of seconds, which counts down from 60.
            return qsTr("The game is still being installed. Connect the charger, or the console will power off in %1 s.").arg(seconds);
        if (shell.criticalOverGame)
            //: %1 is a number of seconds, which counts down from 60.
            return qsTr("The game is paused. Connect the charger, or the console will power off in %1 s. Progress since the game's last save will be lost.").arg(seconds);
        //: %1 is a number of seconds, which counts down from 60.
        return qsTr("Connect the charger, or the console will power off in %1 s.").arg(seconds);
    }

    shown: here && shell.criticalFocus >= 0
    overPowerMenu: shell.criticalInFront
    active: shown && overPowerMenu
    takesTouch: !shell.layersOverGame && !shell.criticalOverGame
    hints: {
        if (shell.requestPending)
            return [];
        const back = {
            button: HintBar.Back,
            label: writes ? buttons[0] : Strings.cancel
        };
        const accept = buttons[shell.criticalFocus] ?? "";
        // A on OK or Cancel does the same as B.
        if (accept === back.label)
            return [back];
        return [back,
            {
                button: HintBar.Accept,
                label: accept
            }
        ];
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        wrapMode: Text.Wrap
        text: qsTr("Battery almost empty")
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Body
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: root.body()
    }

    DialogButtons {
        width: parent.width
        metrics: root.metrics
        labels: root.buttons
        focusIndex: root.active ? root.shell.criticalFocus : -1
        held: root.shell.requestPending
        takesTouch: root.takesTouch && root.active
        onTapped: (index, finger) => root.shell.touchTapped(finger, Shell.CriticalButtons, index)
    }
}
