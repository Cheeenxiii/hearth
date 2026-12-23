import QtQuick
import Hearth.Design
import Hearth.Shell

// The console's battery: an icon filled in five steps, then the percentage.
// Nothing on a console without one.
Row {
    id: root

    required property ShellController shell
    required property Metrics metrics

    visible: shell.batteryPercent >= 0
    spacing: metrics.space3

    ToneIcon {
        anchors.verticalCenter: parent.verticalCenter
        size: root.metrics.iconSize
        name: root.shell.batteryCharging ? "battery-charging" : ["battery-empty", "battery-low", "battery-medium", "battery-high", "battery-full"][Math.round(Math.max(0, root.shell.batteryPercent) / 25)]
        tone: root.shell.batteryTone
        neutral: Tokens.textSecondary
    }

    UiText {
        anchors.verticalCenter: parent.verticalCenter
        metrics: root.metrics
        font.pixelSize: root.metrics.clockSize
        color: Tokens.textSecondary
        //: The charge of the battery: %1 is a percentage.
        text: qsTr("%1 %").arg(root.shell.batteryPercent)
    }
}
