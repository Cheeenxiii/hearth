import QtQuick
import Hearth.Design
import Hearth.Shell

// A list of the time zones over the date and time: its name, then its rows
// down to the hint bar.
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

        x: root.metrics.marginX
        y: root.metrics.contentTop
        metrics: root.metrics
        textStyle: UiText.Heading
    }

    ChoiceList {
        id: list

        x: root.metrics.marginX - root.metrics.rowPadding
        y: title.y + root.metrics.headingLine + root.metrics.space4
        width: parent.width - root.metrics.marginX - x
        maxHeight: root.metrics.contentBottom - y
        shell: root.shell
        metrics: root.metrics
    }
}
