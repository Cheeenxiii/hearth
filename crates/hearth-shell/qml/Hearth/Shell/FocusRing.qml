import QtQuick
import Hearth.Design

// The focus ring around a tile: a gap in the background colour, then the
// ring. Placed in the focused item, it follows its size and radius.
Rectangle {
    id: root

    required property Metrics metrics
    property real targetRadius: 0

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
        border.color: Tokens.bgBase
        border.width: root.metrics.focusGap
    }
}
