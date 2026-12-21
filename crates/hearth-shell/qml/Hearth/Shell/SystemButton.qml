import QtQuick
import Hearth.Design

// A round button of home's system row; focused, it inverts, shows the
// focus ring and its label beneath.
Rectangle {
    id: root

    required property Metrics metrics
    required property string icon
    required property string label
    property bool focused: false

    width: metrics.systemButton
    height: metrics.systemButton
    radius: width / 2
    color: focused ? Tokens.focusFill : Tokens.bgElevated

    Icon {
        anchors.centerIn: parent
        size: root.metrics.iconSize
        name: root.icon
        color: root.focused ? Tokens.textOnFocus : Tokens.textPrimary
    }

    FocusRing {
        visible: root.focused
        metrics: root.metrics
        targetRadius: root.radius
    }

    UiText {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.top: parent.bottom
        anchors.topMargin: root.metrics.space4
        visible: root.focused
        metrics: root.metrics
        textStyle: UiText.Label
        text: root.label
    }
}
