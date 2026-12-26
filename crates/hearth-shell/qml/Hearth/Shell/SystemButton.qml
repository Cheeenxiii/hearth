import QtQuick
import Hearth.Design

// A round button of home's system row; focused, it inverts and shows its
// label under the row.
Rectangle {
    id: root

    required property Metrics metrics
    required property string icon
    // Empty where the name is always written beside the button.
    property string text
    property bool focused: false
    // Whether A only says why nothing happens.
    property bool held: false
    property bool touched: false

    width: metrics.systemButton
    height: metrics.systemButton
    radius: height / 2
    transform: Lift {
        target: root
        focused: root.focused
        touched: root.touched
        focusScale: Tokens.buttonFocusScale
    }
    color: focused && !held ? Tokens.focusFill : Tokens.bgElevated

    Icon {
        anchors.centerIn: parent
        size: root.metrics.systemButtonIcon
        name: root.icon
        color: root.held ? Tokens.textDisabled : root.focused ? Tokens.textOnFocus : Tokens.textPrimary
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
        text: root.text
    }
}
