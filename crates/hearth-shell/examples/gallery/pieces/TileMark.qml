import QtQuick
import Hearth.Design

// What is told about a tile, at its top right.
Rectangle {
    id: root

    required property Metrics metrics
    required property string icon

    anchors.right: parent?.right
    anchors.top: parent?.top
    anchors.margins: metrics.space3
    width: metrics.playerDot
    height: width
    radius: metrics.radiusSmall
    color: Tokens.bgElevated

    Icon {
        anchors.centerIn: parent
        size: root.metrics.captionSize
        name: root.icon
        color: Tokens.textPrimary
    }
}
