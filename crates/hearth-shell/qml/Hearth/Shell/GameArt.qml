import QtQuick
import Hearth.Design
import Hearth.Shell

// The whole art of the game whose options are open, in the right half of a
// page of them, as large as the room there allows.
GameTile {
    required property ShellController shell
    readonly property int game: shell.optionsGame
    readonly property real roomWidth: parent.width / 2 - metrics.space5 - metrics.marginX
    readonly property real roomHeight: parent.height - metrics.descriptionBottom - metrics.contentTop

    x: parent.width - metrics.marginX - width
    y: metrics.contentTop
    width: Math.min(roomWidth, roomHeight * coverRatio)
    height: width / coverRatio
    name: game >= 0 ? shell.titleName(game) : ""
    hue: game >= 0 ? shell.titleHue(game) : 0
    cover: game >= 0 ? shell.titleCover(game) : ""
    coverSize: Math.max(roomWidth, roomHeight)
}
