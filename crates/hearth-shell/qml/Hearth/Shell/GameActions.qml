import QtQuick
import Hearth.Design
import Hearth.Shell

// The icon and the name of each thing that can be done with one game or app.
QtObject {
    id: root

    required property ShellController shell
    readonly property int game: shell.optionsGame
    readonly property var title: shell.optionTitle
    readonly property bool app: shell.titleIsApp(game)
    readonly property bool favourite: title.favourite ?? false
    // Whether the console cannot run it.
    readonly property bool beyond: title.runs === false && game !== shell.suspendedGame

    function icon(entry) {
        switch (entry) {
        case Shell.FavouriteOption:
            return "star";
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

    // One or two words: that of a round button is under it.
    function label(entry) {
        switch (entry) {
        case Shell.FavouriteOption:
            //: On for a game that the player marked as a favourite.
            return qsTr("Favourite");
        case Shell.ButtonsOption:
            //: Where the buttons of a game are on the controller.
            return qsTr("Buttons");
        case Shell.CloseOption:
            //: Closes the game or the app whose page is open.
            return qsTr("Close");
        case Shell.RemoveOption:
            //: Removes the game or the app whose page is open from the console.
            return qsTr("Remove");
        default:
            return game === shell.suspendedGame ? qsTr("Resume") : app ? qsTr("Open") : qsTr("Play");
        }
    }

    // What A does on an entry.
    function hint(entry) {
        if (entry !== Shell.FavouriteOption)
            return qsTr("Choose");
        return favourite ? qsTr("Remove from favourites") : qsTr("Add to favourites");
    }
}
