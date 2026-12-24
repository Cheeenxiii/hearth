import QtQuick
import Hearth.Design
import Hearth.Shell

// Players' controllers went during the game or the app, which is paused until they are
// back or the others go on.
SystemDialog {
    id: root

    readonly property list<int> players: shell.lostPlayers
    readonly property bool several: players.length > 1
    readonly property bool app: shell.titleIsApp(shell.suspendedGame)
    readonly property string goOn: several
        //: A button: goes back to the game or the app without the controllers that went.
        ? qsTr("Continue without them")
        //: A button: goes back to the game or the app without the controller that went.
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
            return app ? qsTr("The app is paused. Turn them back on or reconnect them to continue with them.") : qsTr("The game is paused. Turn them back on or reconnect them to continue with them.");
        //: %L1 is the number of a player, from 1.
        const oneOfApp = qsTr("The app is paused. Turn controller %L1 back on or reconnect it to continue with it.");
        //: %L1 is the number of a player, from 1.
        const oneOfGame = qsTr("The game is paused. Turn controller %L1 back on or reconnect it to continue with it.");
        return (app ? oneOfApp : oneOfGame).arg(players[0] ?? 0);
    }

    shown: shell.lostDialogOpen
    overPowerMenu: shell.lostDialogOverPowerMenu
    active: shown && overPowerMenu && shell.criticalFocus < 0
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
