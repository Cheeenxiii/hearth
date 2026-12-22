import QtQuick
import Hearth.Design
import Hearth.Shell

// The top line of a screen: its own content on the left, the battery and
// the time on the right, hidden while a notice covers them.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    property bool trailingHidden
    default property alias leading: leadingRow.data

    anchors.left: parent.left
    anchors.right: parent.right
    anchors.top: parent.top
    anchors.leftMargin: metrics.marginX
    anchors.rightMargin: metrics.marginX
    anchors.topMargin: metrics.marginTop
    height: metrics.statusBarHeight

    Row {
        id: leadingRow

        anchors.verticalCenter: parent.verticalCenter
        spacing: root.metrics.space3
    }

    StatusGroup {
        visible: !root.trailingHidden
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        shell: root.shell
        metrics: root.metrics
    }
}
