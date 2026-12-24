import QtQuick
import Hearth.Shell

// The picture of a game of the library that its title stands beside: its
// cover, or a plain tile.
GameTile {
    required property ShellController shell
    // Its number in the library; -1 for none.
    required property int game

    implicitHeight: width
    name: ""
    cover: game >= 0 ? shell.titleCover(game) : ""
    coverPart: shell.titleCoverPart(game)
    showsTitle: false
}
