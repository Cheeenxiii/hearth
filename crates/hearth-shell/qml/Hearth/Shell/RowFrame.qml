import QtQuick
import Hearth.Design

// What every row of a list shares: its size, an optional leading icon or
// player dot, and, focused, a background and a frame inside its edge;
// selected, the background alone.
Rectangle {
    id: root

    required property Metrics metrics
    // A Phosphor name; empty for a row without an icon.
    property string icon: ""
    // What the row places there instead of an icon; 0 for nothing.
    property real leadingWidth: icon !== "" ? metrics.iconRow : 0
    property bool focused: false
    property bool selected: false
    // Whether a pending request holds the row, which does nothing meanwhile.
    property bool held: false
    property color tint: held ? Tokens.textDisabled : Tokens.textPrimary
    // Where the content starts, past what leads it.
    readonly property real contentX: metrics.rowPadding + (leadingWidth > 0 ? leadingWidth + metrics.iconGap : 0)

    height: metrics.rowHeight
    radius: metrics.radiusMedium
    transform: Lift {
        target: root
        focused: root.focused
        pressScale: Tokens.rowPressScale
    }
    color: focused || selected ? Tokens.bgElevated : "transparent"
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
