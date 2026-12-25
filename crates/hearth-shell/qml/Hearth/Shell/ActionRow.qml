pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What can be done with a title, on one line: the main action, then round
// buttons with their names.
Row {
    id: root

    required property Metrics metrics
    // The main action and its icon; empty where there is none.
    required property string action
    required property string icon
    // `icon` and `text` of the others.
    required property list<var> others
    // 0 is the main action, whether there is one or not, and -1 none.
    property int focusIndex: 0

    spacing: metrics.narrow ? metrics.space5 : metrics.space6

    PillButton {
        visible: root.action !== ""
        y: (root.metrics.systemButton - height) / 2
        metrics: root.metrics
        focused: root.focusIndex === 0
        icon: root.icon
        text: root.action
    }

    Repeater {
        model: root.others

        delegate: NamedButton {
            required property int index
            required property var modelData

            metrics: root.metrics
            icon: modelData.icon
            text: modelData.text
            focused: root.focusIndex === index + 1
        }
    }
}
