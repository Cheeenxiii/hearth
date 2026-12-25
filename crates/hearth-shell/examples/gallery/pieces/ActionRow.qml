pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The actions of T11 Item: the main one, then round ones with their names.
Row {
    id: root

    required property Metrics metrics
    required property string action
    required property string icon
    // `icon` and `text` of the others.
    required property list<var> others
    // 0 is the main one.
    property int focusIndex: 0

    spacing: metrics.space6

    PillButton {
        y: (root.metrics.systemButton - height) / 2
        metrics: root.metrics
        focused: root.focusIndex === 0
        icon: root.icon
        text: root.action
    }

    Repeater {
        model: root.others

        delegate: Item {
            id: other

            required property var modelData
            required property int index

            width: Math.max(button.width, name.implicitWidth)
            height: name.y + name.height

            SystemButton {
                id: button

                anchors.horizontalCenter: parent.horizontalCenter
                metrics: root.metrics
                icon: other.modelData.icon
                text: ""
                focused: root.focusIndex === other.index + 1
            }

            UiText {
                id: name

                anchors.horizontalCenter: parent.horizontalCenter
                y: button.height + root.metrics.space3
                metrics: root.metrics
                textStyle: UiText.Caption
                color: button.focused ? Tokens.textPrimary : Tokens.textSecondary
                text: other.modelData.text
            }
        }
    }
}
