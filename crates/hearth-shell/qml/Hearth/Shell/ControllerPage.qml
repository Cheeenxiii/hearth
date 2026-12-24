pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The page of a connected controller, or of a controller or a keyboard paired
// over Bluetooth.
Item {
    id: root

    required property Metrics metrics
    required property string title
    // Shell.ControllerPageRow values.
    required property list<int> rows
    // The value of the focused one; -1 for none.
    required property int focusedRow
    // Why the buttons can't be tested; empty when they can.
    required property string testBlocker

    UiText {
        x: root.metrics.rowPadding
        width: parent.width - 2 * x
        metrics: root.metrics
        textStyle: UiText.Heading
        elide: Text.ElideRight
        text: root.title
    }

    Column {
        y: root.metrics.headingLine + root.metrics.space4
        width: parent.width

        Repeater {
            model: root.rows

            delegate: MenuRow {
                required property int modelData
                readonly property bool tests: modelData === Shell.TestButtonsRow

                width: parent.width
                metrics: root.metrics
                text: tests ? Strings.testButtons : qsTr("Forget this device")
                value: tests ? root.testBlocker : ""
                held: value !== ""
                opensPage: tests
                focused: modelData === root.focusedRow
            }
        }
    }
}
