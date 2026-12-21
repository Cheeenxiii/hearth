import QtQuick
import Hearth.Design

// A row of a panel's list, with an optional leading icon; focused, it has a
// frame inside its edge.
Rectangle {
    id: root

    required property Metrics metrics
    property alias text: label.text
    // A Phosphor name; empty for a row without an icon.
    property string icon: ""
    property bool focused: false

    height: metrics.rowHeight
    radius: metrics.radiusMedium
    color: focused ? Tokens.bgElevated : "transparent"
    border.color: Tokens.focusRing
    border.width: focused ? metrics.focusFrameWidth : 0

    Icon {
        id: leading

        visible: root.icon !== ""
        anchors.left: parent.left
        anchors.leftMargin: root.metrics.rowPadding
        anchors.verticalCenter: parent.verticalCenter
        size: root.metrics.iconRow
        name: root.icon
        color: Tokens.textPrimary
    }

    UiText {
        id: label

        anchors.left: leading.visible ? leading.right : parent.left
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        anchors.leftMargin: leading.visible ? root.metrics.iconGap : root.metrics.rowPadding
        anchors.rightMargin: root.metrics.rowPadding
        metrics: root.metrics
        textStyle: UiText.Body
        elide: Text.ElideRight
    }
}
