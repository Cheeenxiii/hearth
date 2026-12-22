import QtQuick
import Hearth.Design
import Hearth.Shell

// That the console's storage is full, or almost.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics

    implicitHeight: Math.max(icon.height, sentence.height)

    Icon {
        id: icon

        anchors.verticalCenter: parent.verticalCenter
        size: root.metrics.iconSize
        name: "warning"
        color: Tokens.warning
    }

    UiText {
        id: sentence

        anchors.left: icon.right
        anchors.leftMargin: root.metrics.space3
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        metrics: root.metrics
        textStyle: UiText.Label
        color: Tokens.warning
        wrapMode: Text.Wrap
        text: root.shell.storageFullness === Shell.StorageOutOfRoom ? qsTr("Storage is full. Games can't save until you make room.") : qsTr("Storage is almost full. Remove games you no longer play.")
    }
}
