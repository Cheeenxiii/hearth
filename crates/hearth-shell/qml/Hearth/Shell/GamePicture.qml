import QtQuick
import Hearth.Shell

// The picture of a game of the library that its title stands beside: its
// cover, or its key colour.
GameTile {
    required property ShellController shell
    // Its number in the library; -1 for none.
    required property int game

    implicitHeight: width
    name: ""
    hue: game >= 0 ? shell.titleHue(game) : 0
    cover: game >= 0 ? shell.titleCover(game) : ""
    showsTitle: false
}
