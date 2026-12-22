pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The game a panel is about: its art, its title and caption lines.
Row {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // The index of the game, or -1.
    required property int game
    required property var captions
    readonly property string name: game >= 0 ? shell.titleName(game) : ""

    spacing: metrics.space4

    GameTile {
        width: root.metrics.panelArt
        height: root.metrics.panelArt
        metrics: root.metrics
        name: root.name
        hue: root.game >= 0 ? root.shell.titleHue(root.game) : 0
        cover: root.game >= 0 ? root.shell.titleCover(root.game) : ""
        showsTitle: false
    }

    Column {
        anchors.verticalCenter: parent.verticalCenter
        width: root.width - root.metrics.panelArt - root.spacing

        Item {
            width: parent.width
            height: title.lineCount * root.metrics.headingLine

            UiText {
                id: title

                anchors.verticalCenter: parent.verticalCenter
                width: parent.width
                metrics: root.metrics
                textStyle: UiText.Heading
                wrapMode: Text.Wrap
                maximumLineCount: 2
                elide: Text.ElideRight
                text: root.name
            }
        }

        Repeater {
            model: root.captions

            delegate: UiText {
                required property string modelData

                height: root.metrics.captionLine
                metrics: root.metrics
                textStyle: UiText.Caption
                color: Tokens.textSecondary
                text: modelData
            }
        }
    }
}
