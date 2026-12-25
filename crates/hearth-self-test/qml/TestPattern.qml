pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design

// The test of the picture: a white frame along the edges, which a picture cut
// or shifted loses, over the primary colours and a ramp of grey, dark where the
// hints are.
Item {
    id: root

    required property Metrics metrics

    Column {
        anchors.fill: parent

        Row {
            width: parent.width
            height: parent.height * 3 / 4

            Repeater {
                model: ["#ff0000", "#00ff00", "#0000ff"]

                delegate: Rectangle {
                    required property color modelData

                    width: root.width / 3
                    height: parent.height
                    color: modelData
                }
            }
        }

        Rectangle {
            width: parent.width
            height: parent.height / 4
            gradient: Gradient {
                orientation: Gradient.Horizontal

                GradientStop {
                    position: 0
                    color: "#ffffff"
                }
                GradientStop {
                    position: 1
                    color: "#000000"
                }
            }
        }
    }

    Rectangle {
        anchors.fill: parent
        color: "transparent"
        border.color: "#ffffff"
        border.width: root.metrics.focusRingWidth
    }
}
