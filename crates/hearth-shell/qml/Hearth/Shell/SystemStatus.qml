import QtQuick
import Hearth.Design
import Hearth.Shell

// The right group of the status bar: the Wi-Fi icon while the console is
// connected by Wi-Fi, then the time.
Row {
    id: root

    required property Metrics metrics
    required property ShellController shell

    spacing: metrics.space4

    Icon {
        visible: root.shell.wifiConnected
        anchors.verticalCenter: parent.verticalCenter
        size: root.metrics.iconSize
        name: "wifi-high"
        color: Tokens.textPrimary
    }

    Clock {
        anchors.verticalCenter: parent.verticalCenter
        metrics: root.metrics
    }
}
