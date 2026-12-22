pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design

// A focused row whose value is being edited, one part at a time.
RowFrame {
    id: root

    property alias text: label.text
    // A `{ text, edited }` for each part and each separator between them.
    required property var parts

    focused: true

    UiText {
        id: label

        anchors.left: parent.left
        anchors.leftMargin: root.contentX
        anchors.verticalCenter: parent.verticalCenter
        metrics: root.metrics
    }

    Row {
        anchors.right: parent.right
        // The text of the last part stays where the value ends.
        anchors.rightMargin: root.metrics.rowPadding - root.metrics.space2
        anchors.verticalCenter: parent.verticalCenter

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
                    color: part.modelData.edited ? Tokens.textOnFocus : root.tint
                    text: part.modelData.text
                }
            }
        }
    }
}
