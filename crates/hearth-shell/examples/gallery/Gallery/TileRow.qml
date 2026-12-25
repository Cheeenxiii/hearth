pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// A row of T10 Browse: its heading, and its tiles.
Column {
    id: root

    required property Metrics metrics
    required property string heading
    required property real tile
    // `name`, `cover`, and what is told on it: `paused`, `mark`, `progress`.
    required property list<var> entries
    // The tile that has the focus; -1 for none.
    property int focusIndex: -1

    spacing: metrics.space4

    UiText {
        x: root.metrics.marginX
        metrics: root.metrics
        textStyle: UiText.Label
        text: root.heading
    }

    Row {
        x: root.metrics.marginX
        spacing: root.metrics.homeTileGap

        Repeater {
            model: root.entries

            delegate: GameTile {
                id: tile

                required property var modelData
                required property int index

                width: root.tile
                height: root.tile
                metrics: root.metrics
                name: modelData.name
                cover: modelData.cover
                titleStyle: root.tile < root.metrics.homeTile ? UiText.Label : UiText.Heading
                paused: modelData.paused === true
                focused: index === root.focusIndex
                z: focused ? 1 : 0
                transform: Scale {
                    origin.x: tile.width / 2
                    origin.y: tile.height / 2
                    xScale: tile.focused ? Tokens.tileFocusScale : 1
                    yScale: xScale
                }

                TileMark {
                    visible: tile.modelData.mark !== undefined
                    metrics: tile.metrics
                    icon: tile.modelData.mark ?? ""
                }

                ProgressBar {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    anchors.margins: tile.metrics.space3
                    visible: tile.modelData.progress !== undefined
                    height: tile.metrics.sliderTrack
                    metrics: tile.metrics
                    share: tile.modelData.progress ?? 0
                }
            }
        }
    }
}
