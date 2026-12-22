import QtQuick
import Hearth.Design

// What a button of the controller does in the game, beside the drawing of the
// controller: the button on the side of the drawing.
RowFrame {
    id: root

    required property bool onLeft
    // The glyph of the button, a `Item` of `metrics.glyphSize`.
    default property alias glyph: glyph.data
    // Empty for a button that does nothing.
    property alias text: label.text

    color: focused ? Tokens.bgElevated : Tokens.bgRaised

    Item {
        id: glyph

        anchors.left: root.onLeft ? undefined : parent.left
        anchors.right: root.onLeft ? parent.right : undefined
        anchors.margins: root.metrics.space4
        anchors.verticalCenter: parent.verticalCenter
        width: root.metrics.glyphSize
        height: root.metrics.glyphSize
    }

    UiText {
        id: label

        anchors.left: root.onLeft ? parent.left : glyph.right
        anchors.right: root.onLeft ? glyph.left : parent.right
        anchors.margins: root.metrics.space3
        anchors.verticalCenter: parent.verticalCenter
        metrics: root.metrics
        horizontalAlignment: root.onLeft ? Text.AlignRight : Text.AlignLeft
        elide: Text.ElideRight
        color: root.tint
    }
}
