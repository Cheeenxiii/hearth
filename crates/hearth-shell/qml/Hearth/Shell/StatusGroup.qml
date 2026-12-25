import QtQuick
import Hearth.Design
import Hearth.Shell

// The right group of the status bar: the airplane in airplane mode, the Wi-Fi
// icon while the console is connected by Wi-Fi, the battery, then the time.
Row {
    id: root

    required property ShellController shell
    required property Metrics metrics
    property bool overPicture: false

    spacing: metrics.space5

    Icon {
        visible: root.shell.airplaneMode
        anchors.verticalCenter: parent.verticalCenter
        size: root.metrics.iconSize
        name: "airplane"
        color: Tokens.textPrimary
    }

    Icon {
        visible: root.shell.wifiConnected
        anchors.verticalCenter: parent.verticalCenter
        size: root.metrics.iconSize
        name: "wifi-high"
        color: Tokens.textPrimary
    }

    BatteryLevel {
        anchors.verticalCenter: parent.verticalCenter
        shell: root.shell
        metrics: root.metrics
        overPicture: root.overPicture
    }

    Clock {
        anchors.verticalCenter: parent.verticalCenter
        metrics: root.metrics
    }
}
