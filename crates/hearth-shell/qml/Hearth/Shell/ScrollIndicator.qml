import QtQuick
import Hearth.Design

// Where the visible part of a list is; hidden when all of it shows.
Rectangle {
    id: root

    required property Metrics metrics
    // Of the list, in the same unit: its length, its visible part and where
    // that part starts.
    required property real total
    required property real shown
    required property real from

    visible: total > shown
    width: metrics.scrollIndicatorWidth
    radius: metrics.scrollIndicatorRadius
    color: Tokens.stroke

    Rectangle {
        y: root.height * Math.min(root.from, root.total - root.shown) / Math.max(1, root.total)
        width: parent.width
        height: root.height * root.shown / Math.max(1, root.total)
        radius: parent.radius
        color: Tokens.textTertiary
    }
}
