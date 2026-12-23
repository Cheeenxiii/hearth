import QtQuick
import Hearth.Design
import Hearth.Shell

// The page of a network that the console knows.
Item {
    id: root

    required property Metrics metrics
    required property bool shown
    // One of the shell's `networks`.
    required property var network
    // The place of the focused row; -1 for none.
    required property int focusIndex
    property string name: ""
    property bool connected: false

    // Kept while the page fades out after the focus has left its network.
    Binding on name {
        when: root.shown
        value: root.network?.name ?? ""
        restoreMode: Binding.RestoreNone
    }

    Binding on connected {
        when: root.shown
        value: root.network?.standing === Shell.ConnectedNetwork
        restoreMode: Binding.RestoreNone
    }

    UiText {
        x: root.metrics.rowPadding
        width: parent.width - 2 * x
        metrics: root.metrics
        textStyle: UiText.Heading
        elide: Text.ElideRight
        text: root.name
    }

    Column {
        y: root.metrics.headingLine + root.metrics.space4
        width: parent.width

        MenuRow {
            width: parent.width
            metrics: root.metrics
            text: root.connected ? qsTr("Disconnect") : qsTr("Connect")
            focused: root.focusIndex === 0
        }

        MenuRow {
            width: parent.width
            metrics: root.metrics
            text: qsTr("Forget this network")
            focused: root.focusIndex === 1
        }
    }

    UiText {
        x: root.metrics.rowPadding
        anchors.bottom: parent.bottom
        width: Math.min(root.metrics.readingWidth, parent.width - 2 * x)
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        visible: root.focusIndex === 0 && root.connected
        text: qsTr("The console stays off this network until you connect again.")
    }
}
