import QtQuick
import Hearth.Design
import Hearth.Shell

// The battery is almost empty: the console sleeps, or powers off, at the end
// of the count, unless the charger is connected or the player goes on. During
// a write, which nothing may cut short, there is no count.
DialogTemplate {
    id: root

    // Whether this window is the one the dialog opens in.
    required property bool here
    readonly property bool writes: shell.criticalRequest < 0
    readonly property bool sleeps: shell.criticalRequest === Shell.Sleep
    readonly property list<string> buttons: {
        if (writes)
            //: A button: closes the dialog of a battery almost empty.
            return [qsTr("OK")];
        //: A button: goes back to the game paused under the dialog.
        const dismiss = shell.criticalOverGame ? qsTr("Keep playing") : qsTr("Close");
        return [sleeps ? qsTr("Sleep") : qsTr("Power off"), dismiss];
    }

    function body() {
        if (writes)
            return qsTr("Connect the charger now.");
        const seconds = shell.criticalSeconds;
        if (sleeps && shell.criticalOverGame)
            //: %1 is a number of seconds, which counts down from 60.
            return qsTr("The game is paused. Connect the charger, or the console will sleep in %1 s.").arg(seconds);
        if (sleeps)
            //: %1 is a number of seconds, which counts down from 60.
            return qsTr("Connect the charger, or the console will sleep in %1 s.").arg(seconds);
        if (shell.criticalOverGame)
            //: %1 is a number of seconds, which counts down from 60.
            return qsTr("The game is paused. Connect the charger, or the console will power off in %1 s. Progress since the game's last save will be lost.").arg(seconds);
        //: %1 is a number of seconds, which counts down from 60.
        return qsTr("Connect the charger, or the console will power off in %1 s.").arg(seconds);
    }

    shown: here && shell.criticalFocus >= 0
    active: shown && shell.criticalInFront
    hints: {
        if (shell.requestPending)
            return [];
        const close = {
            button: HintBar.Back,
            label: qsTr("Close")
        };
        // A on Close or OK does the same as B.
        const dismisses = shell.criticalFocus === buttons.length - 1;
        if (dismisses && (writes || !shell.criticalOverGame))
            return [close];
        return [close,
            {
                button: HintBar.Accept,
                label: buttons[shell.criticalFocus] ?? ""
            }
        ];
    }

    // Over the power menu, unless that one opened later; it keeps its place
    // while it fades out.
    Binding {
        target: root
        property: "z"
        value: root.shell.criticalInFront ? 1 : 0
        when: root.shown
        restoreMode: Binding.RestoreNone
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
    }
}
