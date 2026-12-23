pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design

// The buttons of a stage, one under the other and as wide as the longest label
// asks.
Column {
    id: root

    required property Metrics metrics
    required property var labels
    // The button that draws the focus; -1 for none.
    property int focusIndex: -1
    // Whether every button is greyed, or only the first.
    property bool held: false
    property bool firstHeld: false
    // Beneath the first button, why it is greyed.
    property string reason: ""

    readonly property real buttonWidth: Math.min(width, Math.max(...Array.from(children).map(button => button.implicitWidth)))

    spacing: metrics.space3

    Repeater {
        model: root.labels

        delegate: Item {
            id: entry

            required property int index
            required property string modelData

            implicitWidth: button.implicitWidth
            implicitHeight: reason.visible ? reason.y + reason.height : button.height
            width: root.buttonWidth
            height: implicitHeight

            PillButton {
                id: button

                minWidth: root.metrics.buttonStackWidth
                width: parent.width
                metrics: root.metrics
                focused: entry.index === root.focusIndex
                held: root.held || root.firstHeld && entry.index === 0
                text: entry.modelData
            }

            UiText {
                id: reason

                visible: entry.index === 0 && text !== ""
                y: button.height + root.metrics.space2
                width: parent.width
                metrics: root.metrics
                textStyle: UiText.Label
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                color: Tokens.textSecondary
                text: root.reason
            }
        }
    }
}
