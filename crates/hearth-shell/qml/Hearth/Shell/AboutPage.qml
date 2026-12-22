pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Settings > System > About: what the console is, without what it does not
// know. Nothing here takes focus.
Column {
    id: root

    required property ShellController shell
    required property Metrics metrics

    spacing: metrics.space4

    UiText {
        x: root.metrics.rowPadding
        height: root.metrics.headingLine
        metrics: root.metrics
        textStyle: UiText.Heading
        text: qsTr("About")
    }

    Column {
        width: parent.width

        Repeater {
            model: [
                {
                    label: qsTr("Version"),
                    value: root.shell.consoleVersion !== "" ? qsTr("Hearth %1").arg(root.shell.consoleVersion) : ""
                },
                {
                    label: qsTr("Processor"),
                    value: root.shell.processor
                },
                {
                    label: qsTr("Memory"),
                    value: root.shell.memoryGb > 0 ? qsTr("%1 GB").arg(root.shell.memoryGb) : ""
                }
            ].filter(row => row.value !== "")

            delegate: MenuRow {
                required property var modelData

                width: root.width
                metrics: root.metrics
                text: modelData.label
                value: modelData.value
            }
        }
    }
}
