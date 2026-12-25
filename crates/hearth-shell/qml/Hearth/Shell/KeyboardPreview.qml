pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design

// The letters of the on-screen keyboard, at their places.
Column {
    id: root

    required property Metrics metrics
    // A string for each row.
    required property list<string> letters
    readonly property int longest: Math.max(...letters.map(row => row.length))
    readonly property real side: (width - (longest - 1) * spacing) / longest

    spacing: metrics.keyGap

    Repeater {
        model: root.letters

        delegate: Row {
            id: line

            required property string modelData

            anchors.horizontalCenter: parent.horizontalCenter
            spacing: root.spacing

            Repeater {
                model: line.modelData.split("")

                delegate: Rectangle {
                    id: key

                    required property string modelData

                    width: root.side
                    height: width
                    radius: root.metrics.radiusSmall
                    color: Tokens.bgElevated

                    UiText {
                        anchors.centerIn: parent
                        metrics: root.metrics
                        font.pixelSize: Math.min(metrics.bodySize, key.height / 2)
                        lineHeight: font.pixelSize * metrics.bodyLine / metrics.bodySize
                        text: key.modelData
                    }
                }
            }
        }
    }
}
