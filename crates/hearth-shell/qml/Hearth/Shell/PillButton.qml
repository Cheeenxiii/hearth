import QtQuick
import Hearth.Design

// A dialog button; focused, it inverts.
Rectangle {
    id: root

    required property Metrics metrics
    property alias text: label.text
    property bool focused: false

    width: label.implicitWidth + 2 * metrics.space5
    height: metrics.buttonHeight
    radius: height / 2
    color: focused ? Tokens.focusFill : Tokens.stroke

    UiText {
        id: label

        anchors.centerIn: parent
        metrics: root.metrics
        textStyle: UiText.Label
        bold: true
        color: root.focused ? Tokens.textOnFocus : Tokens.textPrimary
    }
}
