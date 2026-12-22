import QtQuick
import Hearth.Design

// What every row of a list shares: its size, an optional leading icon, and,
// focused, a background and a frame inside its edge.
Rectangle {
    id: root

    required property Metrics metrics
    // A Phosphor name; empty for a row without an icon.
    property string icon: ""
    property bool focused: false
    // Whether a pending request holds the row, which does nothing meanwhile.
    property bool held: false
    readonly property color tint: held ? Tokens.textDisabled : Tokens.textPrimary
    // Where the content starts, past the icon.
    readonly property real contentX: metrics.rowPadding + (icon !== "" ? metrics.iconRow + metrics.iconGap : 0)

    height: metrics.rowHeight
    radius: metrics.radiusMedium
    color: focused ? Tokens.bgElevated : "transparent"
    border.color: Tokens.focusRing
    border.width: focused ? metrics.focusFrameWidth : 0

    Icon {
        visible: root.icon !== ""
        anchors.left: parent.left
        anchors.leftMargin: root.metrics.rowPadding
        anchors.verticalCenter: parent.verticalCenter
        size: root.metrics.iconRow
        name: root.icon
        color: root.tint
    }
}
