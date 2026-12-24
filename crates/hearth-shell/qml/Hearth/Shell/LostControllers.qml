import QtQuick
import Hearth.Design
import Hearth.Shell

// Players' controllers went during the game, which is paused until they are
// back or the others go on.
DialogTemplate {
    id: root

    readonly property list<int> players: shell.lostPlayers
    readonly property bool several: players.length > 1
    readonly property string goOn: several
        //: A button: goes back to the game without the controllers that went.
        ? qsTr("Continue without them")
        //: A button: goes back to the game without the controller that went.
        : qsTr("Continue without it")

    function title() {
        const numbers = Array.from(players, player => Number(player).toLocaleString(Qt.locale(), "f", 0));
        const last = numbers.pop() ?? "";
        if (!several)
            //: %1 is the number of a player, from 1.
            return qsTr("Controller %1 disconnected").arg(last);
        //: %1 is the numbers of some players, such as "1" or "1, 2", and %2 that of another.
        return qsTr("Controllers %1 and %2 disconnected").arg(numbers.join(", ")).arg(last);
    }

    function body() {
        if (several)
            return qsTr("The game is paused. Turn them back on or reconnect them to continue with them.");
        //: %L1 is the number of a player, from 1.
        return qsTr("The game is paused. Turn controller %L1 back on or reconnect it to continue with it.").arg(players[0] ?? 0);
    }

    shown: shell.lostDialogOpen
    active: shown && shell.lostDialogInFront
    hints: [
        {
            button: HintBar.Back,
            label: qsTr("Back")
        },
        {
            button: HintBar.Accept,
            label: goOn
        }
    ]

    // Over the power menu, unless that one opened later; it keeps its place
    // while it fades out.
    Binding {
        target: root
        property: "z"
        value: root.shell.lostDialogInFront ? 1 : 0
        when: root.shown
        restoreMode: Binding.RestoreNone
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        wrapMode: Text.Wrap
        text: root.title()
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
        labels: [root.goOn]
        focusIndex: root.active ? 0 : -1
    }
}
