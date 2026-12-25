import QtQuick
import Hearth.Design

// A Button of the design system; focused, it inverts. On its own it is as
// wide as its label and padding, and at least `minWidth`; a template may give
// it a width of its own, in which a longer label wraps and the button grows.
// Greyed, it keeps its look and focus shows as a frame.
// The main action of an item has an icon before its label.
Rectangle {
    id: root

    required property Metrics metrics
    property alias text: label.text
    property string icon
    property real minWidth: metrics.buttonMinWidth
    property bool focused: false
    property bool touched: false
    // Whether the button has nothing to do for now, and is greyed.
    property bool held: false

    readonly property real iconRoom: icon === "" ? 0 : metrics.iconRow + metrics.space3

    implicitWidth: Math.max(minWidth, iconRoom + label.implicitWidth + 2 * metrics.buttonPadding)
    implicitHeight: Math.max(metrics.buttonHeight, label.implicitHeight + 2 * metrics.frameRoom)
    radius: metrics.buttonHeight / 2
    transform: Lift {
        target: root
        focused: root.focused
        touched: root.touched
    }
    color: focused && !held ? Tokens.focusFill : Tokens.stroke
    border.color: Tokens.focusRing
    border.width: focused && held ? metrics.focusFrameWidth : 0

    Icon {
        anchors.verticalCenter: parent.verticalCenter
        anchors.right: label.horizontalCenter
        anchors.rightMargin: label.contentWidth / 2 + root.metrics.space3
        visible: root.icon !== ""
        size: root.metrics.iconRow
        name: root.icon
        color: label.color
    }

    UiText {
        id: label

        anchors.fill: parent
        anchors.leftMargin: root.metrics.buttonPadding + root.iconRoom
        anchors.rightMargin: root.metrics.buttonPadding
        metrics: root.metrics
        textStyle: UiText.Label
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        color: root.held ? Tokens.textDisabled : root.focused ? Tokens.textOnFocus : Tokens.textPrimary
    }
}
