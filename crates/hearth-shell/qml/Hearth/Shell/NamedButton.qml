import QtQuick
import Hearth.Design
import Hearth.Shell

// A round button with its name under it, in a line of them.
Item {
    id: root

    required property Metrics metrics
    required property string icon
    required property string text
    property bool focused: false
    // Whether A only says why nothing happens.
    property alias held: button.held
    // Whether the name shows without the focus.
    property bool named: true
    // The width that the button takes with its name.
    readonly property real fullWidth: Math.max(button.width, name.implicitWidth)

    width: named ? fullWidth : button.width
    height: name.y + name.height

    SystemButton {
        id: button

        anchors.horizontalCenter: parent.horizontalCenter
        metrics: root.metrics
        icon: root.icon
        text: root.text
        labelled: false
        focused: root.focused
    }

    UiText {
        id: name

        anchors.horizontalCenter: parent.horizontalCenter
        y: button.height + root.metrics.space3
        visible: root.named || root.focused
        metrics: root.metrics
        textStyle: UiText.Label
        color: root.focused ? Tokens.textPrimary : Tokens.textSecondary
        text: root.text
    }
}
