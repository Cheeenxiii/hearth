import QtQuick
import Hearth.Design

// A list of choices on a page of its own: its name, then its rows, which
// scroll past the height of the page, and at the bottom what it is for, if
// anything needs to be said.
Item {
    id: root

    required property Metrics metrics
    property alias title: title.text
    property alias description: description.text
    property alias rows: list.rows
    property alias focusIndex: list.focusIndex
    property alias showsFocus: list.showsFocus

    UiText {
        id: title

        x: root.metrics.rowPadding
        width: parent.width - 2 * x
        metrics: root.metrics
        textStyle: UiText.Heading
        elide: Text.ElideRight
    }

    ChoiceList {
        id: list

        y: root.metrics.headingLine + root.metrics.space4
        width: parent.width
        maxHeight: (description.text !== "" ? description.y - root.metrics.space4 : parent.height) - y
        metrics: root.metrics
    }

    UiText {
        id: description

        x: root.metrics.rowPadding
        anchors.bottom: parent.bottom
        width: Math.min(root.metrics.readingWidth, parent.width - 2 * x)
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
    }
}
