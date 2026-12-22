import QtQuick
import Hearth.Design
import Hearth.Shell

// A list of choices on a page of its own: its name, then its rows, which
// scroll past the height of the page.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    property alias title: title.text
    property alias rows: list.rows
    property alias focusIndex: list.focusIndex
    property alias showsFocus: list.showsFocus

    UiText {
        id: title

        x: root.metrics.rowPadding
        metrics: root.metrics
        textStyle: UiText.Heading
    }

    ChoiceList {
        id: list

        y: root.metrics.headingLine + root.metrics.space4
        width: parent.width
        maxHeight: parent.height - y
        shell: root.shell
        metrics: root.metrics
    }
}
