import QtQuick
import Hearth.Design

// A row of a panel's list, with an optional leading icon and an optional
// value that left and right cycle; focused, it has a frame inside its edge.
Rectangle {
    id: root

    required property Metrics metrics
    property alias text: label.text
    // A Phosphor name; empty for a row without an icon.
    property string icon: ""
    // Empty for a row without a value.
    property string value: ""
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
        anchors.right: root.value !== "" ? choice.left : parent.right
        anchors.verticalCenter: parent.verticalCenter
        anchors.leftMargin: leading.visible ? root.metrics.iconGap : root.metrics.rowPadding
        anchors.rightMargin: root.metrics.rowPadding
        metrics: root.metrics
        textStyle: UiText.Body
        elide: Text.ElideRight
    }

    Row {
        id: choice

        readonly property color tint: root.focused ? Tokens.textPrimary : Tokens.textSecondary

        visible: root.value !== ""
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        // The stroke of the right chevron ends where the values end.
        anchors.rightMargin: root.metrics.rowPadding - (root.focused ? root.metrics.chevronOffset : 0)
        spacing: root.metrics.space2

        Icon {
            visible: root.focused
            anchors.verticalCenter: parent.verticalCenter
            size: root.metrics.chevronSize
            name: "caret-left"
            color: choice.tint
        }

        UiText {
            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(implicitWidth, root.metrics.panelValueMaxWidth)
            metrics: root.metrics
            textStyle: UiText.Body
            elide: Text.ElideRight
            color: choice.tint
            text: root.value
        }

        Icon {
            visible: root.focused
            anchors.verticalCenter: parent.verticalCenter
            size: root.metrics.chevronSize
            name: "caret-right"
            color: choice.tint
        }
    }
}
