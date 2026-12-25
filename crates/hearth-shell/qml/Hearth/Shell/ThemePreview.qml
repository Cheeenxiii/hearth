pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Home with a theme, small: its picture, and the first tiles over it.
Rectangle {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // By its place in `ShellController.themes`.
    required property int theme

    implicitHeight: Math.min(metrics.previewHeight, width * 9 / 16)
    color: Tokens.bgBase
    clip: true

    Metrics {
        id: small

        viewWidth: root.width
        viewHeight: root.height
        panelHeight: 0
        uiScale: 1
    }

    Backdrop {
        anchors.fill: parent
        shell: root.shell
        theme: root.theme
    }

    Row {
        x: small.marginX
        y: root.height - small.systemRowBottom - small.homeButton - small.homeRowGap - small.homeTile
        spacing: small.homeTileGap

        Repeater {
            model: root.shell.recentSlots

            delegate: Item {
                id: slot

                required property int index
                readonly property int game: root.shell.recentGames[index] ?? -1

                width: small.homeTile
                height: width

                GameTile {
                    anchors.fill: parent
                    visible: slot.game >= 0
                    metrics: small
                    color: Tokens.bgTile
                    name: slot.game >= 0 ? root.shell.titleName(slot.game) : ""
                    cover: slot.game >= 0 ? root.shell.titleCover(slot.game) : ""
                    coverSize: 2 * root.metrics.homeTile
                }

                EmptySlot {
                    anchors.fill: parent
                    visible: slot.game < 0
                    metrics: small
                }
            }
        }
    }
}
