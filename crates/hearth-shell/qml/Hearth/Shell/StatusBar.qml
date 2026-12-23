import QtQuick
import Hearth.Design
import Hearth.Shell

// The top line of a screen: its own content on the left and, on Home, the
// Wi-Fi icon, the battery and the time on the right, hidden while a notice or
// the level indicator covers them.
Item {
    id: root

    required property Metrics metrics
    required property ShellController shell
    property bool showsTime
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
        opacity: root.showsTime ? 1 : 0
        visible: opacity > 0 && root.shell.notices.length === 0 && !root.shell.indicatorShown
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        shell: root.shell
        metrics: root.metrics

        CrossFade on opacity {}
    }
}
