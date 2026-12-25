import QtQuick
import Hearth.Design
import Hearth.Shell

// What can be done with one game or app, in a panel from the left over home.
OptionsPanel {
    id: root

    readonly property int game: shell.optionsGame
    readonly property var title: shell.optionTitle
    readonly property bool app: shell.titleIsApp(game)

    entries: shell.optionEntries
    focusIndex: shell.optionFocus
    pages: [Shell.DetailsOption, Shell.ButtonsOption]
    apart: [Shell.CloseOption, Shell.RemoveOption]
    toggle: Shell.FavouriteOption
    on: title.favourite ?? false
    acceptLabel: {
        if (entries[focusIndex] !== toggle)
            return qsTr("Choose");
        return on ? qsTr("Remove from favourites") : qsTr("Add to favourites");
    }
    icon: entry => {
        switch (entry) {
        case Shell.FavouriteOption:
            return "star";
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

    label: entry => {
        switch (entry) {
        case Shell.FavouriteOption:
            //: A row that is on for a game that the player marked as a favourite.
            return qsTr("Favourite");
        case Shell.DetailsOption:
            return app ? qsTr("App details") : qsTr("Game details");
        case Shell.ButtonsOption:
            //: Where the buttons of a game are on the controller.
            return qsTr("Buttons");
        case Shell.CloseOption:
            return app ? qsTr("Close app") : qsTr("Close game");
        case Shell.RemoveOption:
            return app ? qsTr("Remove app") : qsTr("Remove game");
        default:
            return game === shell.suspendedGame ? qsTr("Resume") : app ? qsTr("Open") : qsTr("Play");
        }
    }

    header: PanelGameHeader {
        width: parent.width
        shell: root.shell
        metrics: root.metrics
        game: root.game
        captions: {
            if (root.title.runs === false && root.game !== root.shell.suspendedGame)
                return [qsTr("Can't run on this console")];
            const last = root.title.lastPlayed;
            if (last === undefined)
                return [root.app ? qsTr("Never opened") : qsTr("Never played")];
            const day = WallClock.day(last, WallClock.today);
            if (root.app)
                //: %1 is a day, such as "Today" or "18 July 2026".
                return [qsTr("Last opened: %1").arg(day)];
            return [
                //: %1 is the total time a game has been played, such as "12 h 40 min".
                qsTr("Played %1").arg(Strings.duration(root.title.playSeconds)),
                //: %1 is a day, such as "Today" or "18 July 2026".
                qsTr("Last played: %1").arg(day)
            ];
        }
    }
}
