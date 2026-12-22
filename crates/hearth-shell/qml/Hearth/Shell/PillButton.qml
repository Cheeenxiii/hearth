import QtQuick
import Hearth.Design

// A Button of the design system; focused, it inverts. On its own it is as
// wide as its label and padding, and at least `buttonMinWidth`; a template
// may give it a width of its own. Greyed, it keeps its look and
// focus shows as a frame.
Rectangle {
    id: root

    required property Metrics metrics
    property alias text: label.text
    property bool focused: false
    // Whether the button has nothing to do for now, and is greyed.
    property bool held: false

    // What the whole label takes, on one line.
    readonly property real labelWidth: label.implicitWidth + 2 * metrics.buttonPadding

    implicitWidth: Math.max(metrics.buttonMinWidth, labelWidth)
    height: metrics.buttonHeight
    radius: height / 2
    color: focused && !held ? Tokens.focusFill : Tokens.stroke
    border.color: Tokens.focusRing
    border.width: focused && held ? metrics.focusFrameWidth : 0

    UiText {
        id: label

        anchors.fill: parent
        anchors.leftMargin: root.metrics.buttonPadding
        anchors.rightMargin: root.metrics.buttonPadding
        metrics: root.metrics
        textStyle: UiText.Label
        horizontalAlignment: Text.AlignHCenter
        elide: Text.ElideRight
        color: root.held ? Tokens.textDisabled : root.focused ? Tokens.textOnFocus : Tokens.textPrimary
    }
}
