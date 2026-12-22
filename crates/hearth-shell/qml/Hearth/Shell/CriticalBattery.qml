import QtQuick
import Hearth.Design
import Hearth.Shell

// The battery is almost empty: the console sleeps, or powers off, at the end
// of the count, unless the charger is connected or the player goes on.
DialogTemplate {
    id: root

    // Whether this window is the one the dialog opens in.
    required property bool here
    readonly property string power: shell.criticalSleeps ? qsTr("Sleep") : qsTr("Power off")
    readonly property string dismiss: shell.criticalOverGame ? qsTr("Keep playing") : qsTr("Close")

    function body() {
        const seconds = shell.criticalSeconds;
        if (shell.criticalSleeps)
            return shell.criticalOverGame ? qsTr("The game is paused. Connect the charger, or the console will sleep in %1 s.").arg(seconds) : qsTr("Connect the charger, or the console will sleep in %1 s.").arg(seconds);
        return shell.criticalOverGame ? qsTr("The game is paused. Connect the charger, or the console will power off in %1 s. Progress since the game's last save will be lost.").arg(seconds) : qsTr("Connect the charger, or the console will power off in %1 s.").arg(seconds);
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
        // A on Close reads the same as B.
        if (shell.criticalFocus === 1 && !shell.criticalOverGame)
            return [close];
        return [close,
            {
                button: HintBar.Accept,
                label: shell.criticalFocus === 0 ? power : dismiss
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

    Row {
        id: buttons

        readonly property real buttonWidth: (width - spacing) / 2

        width: parent.width
        spacing: root.metrics.space3

        PillButton {
            width: buttons.buttonWidth
            metrics: root.metrics
            focused: root.shell.criticalFocus === 0
            held: root.shell.requestPending
            text: root.power
        }

        PillButton {
            width: buttons.buttonWidth
            metrics: root.metrics
            focused: root.shell.criticalFocus === 1
            held: root.shell.requestPending
            text: root.dismiss
        }
    }
}
