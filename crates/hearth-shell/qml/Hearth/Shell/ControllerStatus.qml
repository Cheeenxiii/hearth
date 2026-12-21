pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Hearth.Design

// The left of the status bar on screens without a title: one controller
// icon, then the dot of each player, in order.
RowLayout {
    id: root

    required property Metrics metrics
    // Player numbers, in order.
    required property list<int> players

    spacing: metrics.space2

    Icon {
        Layout.alignment: Qt.AlignVCenter
        size: root.metrics.iconSize
        name: "game-controller"
        color: Tokens.textPrimary
    }

    Repeater {
        model: root.players

        delegate: PlayerDot {
            required property int modelData

            Layout.alignment: Qt.AlignVCenter
            metrics: root.metrics
            player: modelData
        }
    }
}
