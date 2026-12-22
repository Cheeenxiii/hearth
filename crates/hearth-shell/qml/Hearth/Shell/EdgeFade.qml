import QtQuick
import Hearth.Design

// The edge of the area a list scrolls in: opaque where the area ends, clear
// `height` further.
Rectangle {
    id: root

    // What the list lies on.
    required property color surface
    // Whether it is the bottom edge rather than the top one.
    property bool atBottom: false
    readonly property color clear: Qt.alpha(surface, 0)

    gradient: Gradient {
        GradientStop {
            position: 0
            color: root.atBottom ? root.clear : root.surface
        }
        GradientStop {
            position: 1
            color: root.atBottom ? root.surface : root.clear
        }
    }
}
