import QtQuick
import Hearth.Design

// How much of a task is done; while that is unknown, a part of the bar
// slides along it, or stands still with reduced motion.
Rectangle {
    id: root

    required property Metrics metrics
    // From 0 to 1; negative while unknown.
    required property real share
    property bool reducedMotion: false
    // Where the sliding part is, from 0 to 1.
    property real slide: 0

    height: metrics.meterHeight
    radius: height / 2
    color: Tokens.strokeStrong

    Rectangle {
        readonly property bool known: root.share >= 0

        x: known ? 0 : (root.width - width) * root.slide
        width: known ? Math.min(root.width, Math.max(height, root.width * root.share)) : root.width / 4
        height: parent.height
        radius: height / 2
        visible: root.share !== 0
        color: Tokens.accent
    }

    SequentialAnimation on slide {
        running: root.visible && root.share < 0 && !root.reducedMotion
        loops: Animation.Infinite

        NumberAnimation {
            to: 1
            duration: Tokens.spinnerPeriod
            easing.type: Tokens.easingMove
        }
        NumberAnimation {
            to: 0
            duration: Tokens.spinnerPeriod
            easing.type: Tokens.easingMove
        }
    }
}
