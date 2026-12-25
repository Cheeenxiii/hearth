pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// A game on a screen as the settings of the picture show it: its cover stands
// for its picture, at the size that a small console draws.
Rectangle {
    id: root

    required property ShellController shell
    required property Metrics metrics
    required property url cover
    // The lines of the picture of a small console.
    readonly property int lines: 144
    readonly property real side: height
    readonly property bool original: shell.picture === Shell.OriginalPicture

    implicitHeight: Math.min(metrics.previewHeight, width * 9 / 16)
    color: Tokens.screenBlack
    clip: true

    Image {
        anchors.fill: parent
        visible: !root.shell.fillScreen && root.shell.surround === Shell.BlurredPicture
        source: visible ? root.cover : ""
        // So few pixels, spread smoothly, are a blur.
        sourceSize: Qt.size(8, 8)
        fillMode: Image.PreserveAspectCrop
        opacity: Tokens.idleDimLevel
    }

    Image {
        id: game

        anchors.centerIn: parent
        width: root.shell.fillScreen ? root.width : root.side
        height: root.side
        source: root.cover
        sourceSize: Qt.size(root.lines, root.lines)
        fillMode: root.shell.fillScreen ? Image.Stretch : Image.PreserveAspectCrop
        smooth: root.shell.picture === Shell.SoftPicture
    }

    // The gaps between the lines of the console's own screen.
    Repeater {
        model: root.original ? root.lines : 0

        delegate: Rectangle {
            required property int index

            x: game.x
            y: (index + 1) * root.side / root.lines - height
            width: game.width
            height: root.side / root.lines / 3
            color: Tokens.scrimLight
        }
    }
}
