pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design

// How far a sequence of steps is: the current one is a pill.
Row {
    id: root

    required property Metrics metrics
    // From 1.
    required property int step
    required property int steps

    spacing: metrics.stepDot

    Repeater {
        model: root.steps

        delegate: Rectangle {
            required property int index
            readonly property bool current: index === root.step - 1

            width: current ? root.metrics.stepDotActive : root.metrics.stepDot
            height: root.metrics.stepDot
            radius: height / 2
            color: current ? Tokens.accent : Tokens.strokeStrong
        }
    }
}
