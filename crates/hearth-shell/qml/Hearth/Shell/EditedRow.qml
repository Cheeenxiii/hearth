pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design

// A focused row whose value is being edited, one part at a time. Parts too long
// to stand beside the label go under it, smaller.
RowFrame {
    id: root

    property alias text: label.text
    // A `{ text, edited }` for each part and each separator between them.
    required property var parts

    readonly property bool stacked: contentX + label.implicitWidth + metrics.space3 + partsSize.advanceWidth + 2 * metrics.space2 * parts.length + metrics.rowPadding > width

    focused: true
    textHeight: metrics.bodyLine + (stacked ? metrics.captionLine : 0)

    TextMetrics {
        id: partsSize

        font: label.font
        text: root.parts.map(part => part.text).join("")
    }

    UiText {
        id: label

        anchors.left: parent.left
        anchors.leftMargin: root.contentX
        anchors.verticalCenter: parent.verticalCenter
        anchors.verticalCenterOffset: (root.metrics.bodyLine - root.textHeight) / 2
        metrics: root.metrics
    }

    Row {
        anchors.right: parent.right
        // The text of the last part stays where the value ends.
        anchors.rightMargin: root.metrics.rowPadding - root.metrics.space2
        anchors.verticalCenter: parent.verticalCenter
        anchors.verticalCenterOffset: root.stacked ? root.metrics.bodyLine / 2 : 0

        Repeater {
            model: root.parts

            delegate: Rectangle {
                id: part

                required property var modelData

                width: partText.implicitWidth + 2 * root.metrics.space2
                height: partText.implicitHeight + 2 * root.metrics.space1
                radius: root.metrics.radiusSmall
                color: modelData.edited ? Tokens.focusFill : "transparent"

                UiText {
                    id: partText

                    anchors.centerIn: parent
                    metrics: root.metrics
                    textStyle: root.stacked ? UiText.Caption : UiText.Body
                    color: part.modelData.edited ? Tokens.textOnFocus : root.tint
                    text: part.modelData.text
                }
            }
        }
    }
}
