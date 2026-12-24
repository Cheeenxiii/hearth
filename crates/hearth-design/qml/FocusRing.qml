import QtQuick
import Hearth.Design

// The focus ring around a tile: a gap in the colour of what is under it, then
// the ring. Placed in the focused item, it follows its size and radius.
Rectangle {
    id: root

    required property Metrics metrics
    property real targetRadius: 0
    property color surface: Tokens.bgBase

    anchors.fill: parent
    anchors.margins: -(metrics.focusGap + metrics.focusRingWidth)
    radius: targetRadius + metrics.focusGap + metrics.focusRingWidth
    color: "transparent"
    border.color: Tokens.focusRing
    border.width: metrics.focusRingWidth

    Rectangle {
        anchors.fill: parent
        anchors.margins: root.metrics.focusRingWidth
        radius: root.targetRadius + root.metrics.focusGap
        color: "transparent"
        border.color: root.surface
        border.width: root.metrics.focusGap
    }
}
