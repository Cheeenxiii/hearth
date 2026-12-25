pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design

// What a panel is about: its picture, its title and caption lines.
Row {
    id: root

    required property Metrics metrics
    required property string name
    required property var captions
    default property alias picture: art.data

    spacing: metrics.space4

    Item {
        id: art

        width: root.metrics.panelArt
        height: width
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

            delegate: Item {
                id: caption

                required property string modelData

                width: parent.width
                height: line.lineCount * root.metrics.captionLine

                UiText {
                    id: line

                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width
                    metrics: root.metrics
                    textStyle: UiText.Caption
                    color: Tokens.textSecondary
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                    text: caption.modelData
                }
            }
        }
    }
}
