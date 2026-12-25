import QtQuick
import Hearth.Design

// What has the focus in a list, beside its rows: its picture, then its name and
// its explanation. Without a picture, the name is level with the first row.
Item {
    id: root

    required property Metrics metrics
    // Drawn at the width it is given, at its own height or at what the texts
    // leave; null for none.
    property Component picture: null
    property alias name: name.text
    property alias text: explanation.text

    Item {
        id: frame

        width: parent.width
        height: Math.min(loader.implicitHeight, parent.height - texts.height - root.metrics.space5)

        Loader {
            id: loader

            anchors.fill: parent
            active: root.visible
            sourceComponent: root.picture
        }
    }

    Column {
        id: texts

        y: loader.implicitHeight > 0 ? frame.height + root.metrics.space5 : root.metrics.captionLine + root.metrics.space2 + (root.metrics.rowHeight - root.metrics.headingLine) / 2
        width: parent.width
        spacing: root.metrics.space3

        UiText {
            id: name

            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Heading
            wrapMode: Text.Wrap
            maximumLineCount: 2
            elide: Text.ElideRight
        }

        UiText {
            id: explanation

            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Label
            color: Tokens.textSecondary
            wrapMode: Text.Wrap
        }
    }
}
