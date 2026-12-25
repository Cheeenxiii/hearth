import QtQuick
import Hearth.Design

// What every row of a list shares: a height that holds its text, an optional
// leading icon or player dot, and, focused, a background and a frame inside its edge;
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
    property bool touched: false
    // Whether the row is greyed: a pending request holds it, or what it does
    // is not possible.
    property bool held: false
    property color tint: held ? Tokens.textDisabled : Tokens.textPrimary
    // The height of its lines of text.
    property real textHeight: metrics.bodyLine
    // For a RowList: the gap above the row, then the header above it, and what
    // is under it.
    property real gapAbove: 0
    property real headerHeight: 0
    property real footerHeight: 0
    // Where the content starts, past what leads it.
    readonly property real contentX: metrics.rowPadding + (leadingWidth > 0 ? leadingWidth + metrics.iconGap : 0)

    implicitHeight: Math.max(metrics.rowHeight, textHeight + 2 * metrics.frameRoom)
    radius: metrics.radiusMedium
    transform: Lift {
        target: root
        focused: root.focused
        touched: root.touched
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
