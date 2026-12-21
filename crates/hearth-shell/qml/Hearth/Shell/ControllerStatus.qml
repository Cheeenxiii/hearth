pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design

// The left of the status bar on screens without a title: one controller
// icon, then the dot of each player, in order.
Row {
    id: root

    required property Metrics metrics
    // Player numbers, in order.
    required property list<int> players

    spacing: metrics.space2

    Icon {
        anchors.verticalCenter: parent.verticalCenter
        size: root.metrics.iconSize
        name: "sports_esports"
        color: Tokens.textPrimary
    }

    Repeater {
        model: root.players

        delegate: PlayerDot {
            required property int modelData

            anchors.verticalCenter: parent.verticalCenter
            metrics: root.metrics
            player: modelData
        }
    }
}
