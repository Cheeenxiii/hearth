pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What can be done with one game, in a panel from the left over home.
PanelTemplate {
    id: root

    readonly property int game: shell.optionsGame
    readonly property var title: shell.optionTitle

    function icon(entry) {
        switch (entry) {
        case Shell.DetailsOption:
            return "info";
        case Shell.ButtonsOption:
            return "game-controller";
        case Shell.CloseOption:
            return "x";
        case Shell.RemoveOption:
            return "trash";
        default:
            return "play";
        }
    }

    function label(entry) {
        switch (entry) {
        case Shell.DetailsOption:
            return qsTr("Game details");
        case Shell.ButtonsOption:
            //: Where the buttons of a game are on the controller.
            return qsTr("Buttons");
        case Shell.CloseOption:
            return qsTr("Close game");
        case Shell.RemoveOption:
            return qsTr("Remove game");
        default:
            return game === shell.suspendedGame ? qsTr("Resume") : qsTr("Play");
        }
    }

    focusIndex: shell.optionFocus
    header: PanelGameHeader {
        width: parent.width
        shell: root.shell
        metrics: root.metrics
        game: root.game
        captions: root.title.runs === false && root.game !== root.shell.suspendedGame ? [qsTr("Can't run on this console")] : root.title.lastPlayed === undefined ? [qsTr("Never played")] : [
            //: %1 is the total time a game has been played, such as "12 h 40 min".
            qsTr("Played %1").arg(Strings.duration(root.title.playSeconds)),
            //: %1 is a day, such as "Today" or "18 July 2026".
            qsTr("Last played: %1").arg(WallClock.day(root.title.lastPlayed, WallClock.today))
        ]
    }

    Repeater {
        model: root.shell.optionEntries

        delegate: MenuRow {
            required property int index
            required property int modelData

            // Closing the game or removing it stands apart.
            gapAbove: modelData === Shell.CloseOption || modelData === Shell.RemoveOption ? root.metrics.space4 : 0
            y: root.places[index]?.top ?? 0
            width: root.rowWidth
            metrics: root.metrics
            text: root.label(modelData)
            icon: root.icon(modelData)
            opensPage: modelData === Shell.DetailsOption || modelData === Shell.ButtonsOption
            focused: index === root.shell.optionFocus && root.showsFocus
        }
    }
}
