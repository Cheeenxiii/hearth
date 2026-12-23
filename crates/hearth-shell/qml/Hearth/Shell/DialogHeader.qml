import QtQuick
import Hearth.Design

// The top of a dialog about a game or a profile: its picture, then the title,
// with a line under it that may start with a smaller picture.
Row {
    id: root

    required property Metrics metrics
    required property string title
    property string subtitle: ""
    default property alias picture: art.data
    property alias subtitlePicture: small.data
    // The width that holds the title on one line.
    readonly property real titleWidth: art.width + spacing + heading.implicitWidth

    spacing: metrics.space4

    Item {
        id: art

        anchors.verticalCenter: parent.verticalCenter
        width: root.metrics.dialogArt
        height: width
    }

    Column {
        id: text

        anchors.verticalCenter: parent.verticalCenter
        width: root.width - art.width - root.spacing
        spacing: small.visible ? root.metrics.space2 : 0

        UiText {
            id: heading

            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Title
            wrapMode: Text.Wrap
            maximumLineCount: 2
            elide: Text.ElideRight
            text: root.title
        }

        Row {
            id: line

            visible: root.subtitle !== ""
            spacing: root.metrics.space3

            Item {
                id: small

                visible: children.length > 0
                width: root.metrics.rowArt
                height: width
            }

            UiText {
                anchors.verticalCenter: parent.verticalCenter
                width: text.width - (small.visible ? small.width + line.spacing : 0)
                metrics: root.metrics
                textStyle: UiText.Label
                color: Tokens.textSecondary
                wrapMode: Text.Wrap
                maximumLineCount: 2
                elide: Text.ElideRight
                text: root.subtitle
            }
        }
    }
}
