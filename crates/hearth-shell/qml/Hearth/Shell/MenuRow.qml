import QtQuick
import Hearth.Design

// A row of a panel's list; focused, it inverts.
Rectangle {
    id: root

    required property Metrics metrics
    property alias text: label.text
    property bool focused: false
    property bool danger: false

    height: metrics.rowHeight
    radius: metrics.radiusMedium
    color: focused ? Tokens.focusFill : "transparent"

    UiText {
        id: label

        anchors.left: parent.left
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        anchors.leftMargin: root.metrics.rowPadding
        anchors.rightMargin: root.metrics.rowPadding
        metrics: root.metrics
        textStyle: UiText.Body
        elide: Text.ElideRight
        color: {
            if (root.danger)
                return root.focused ? Tokens.dangerOnFocus : Tokens.danger;
            return root.focused ? Tokens.textOnFocus : Tokens.textPrimary;
        }
    }
}
