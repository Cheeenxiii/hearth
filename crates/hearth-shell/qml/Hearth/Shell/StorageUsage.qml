import QtQuick
import Hearth.Design
import Hearth.Shell

// How full the console's storage is, and a warning once room is short.
Column {
    id: root

    required property ShellController shell
    required property Metrics metrics
    readonly property real used: shell.storageTotal - shell.storageFree

    spacing: metrics.space3

    ProgressBar {
        width: parent.width
        metrics: root.metrics
        share: root.shell.storageTotal > 0 ? root.used / root.shell.storageTotal : 0
    }

    UiText {
        metrics: root.metrics
        textStyle: UiText.Label
        color: Tokens.textSecondary
        //: Two sizes, such as "420 GB used of 512 GB".
        text: qsTr("%1 used of %2").arg(Strings.size(root.used)).arg(Strings.size(root.shell.storageTotal))
    }

    Row {
        visible: root.shell.storageRoom !== Shell.EnoughRoom
        width: parent.width
        spacing: root.metrics.iconGap

        Icon {
            id: icon

            size: root.metrics.iconRow
            name: "warning"
            color: Tokens.warning
        }

        UiText {
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width - icon.width - parent.spacing
            metrics: root.metrics
            textStyle: UiText.Label
            color: Tokens.warning
            wrapMode: Text.Wrap
            text: root.shell.storageRoom === Shell.FullStorage ? qsTr("Storage is full. Games can't save until you make room.") : qsTr("Storage is almost full. Remove games you no longer play.")
        }
    }
}
