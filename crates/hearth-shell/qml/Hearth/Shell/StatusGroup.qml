import QtQuick
import Hearth.Design
import Hearth.Shell

// The right group of the status bar: the battery, then the time.
Row {
    id: root

    required property ShellController shell
    required property Metrics metrics

    spacing: metrics.space5

    BatteryLevel {
        anchors.verticalCenter: parent.verticalCenter
        shell: root.shell
        metrics: root.metrics
    }

    Clock {
        anchors.verticalCenter: parent.verticalCenter
        metrics: root.metrics
    }
}
