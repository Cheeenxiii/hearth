pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The game a panel is about: its art, its title and caption lines.
Row {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Negative for none.
    required property int game
    required property var captions
    readonly property string name: game >= 0 ? shell.titleName(game) : ""

    spacing: metrics.space4

    GamePicture {
        width: root.metrics.panelArt
        metrics: root.metrics
        shell: root.shell
        game: root.game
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
