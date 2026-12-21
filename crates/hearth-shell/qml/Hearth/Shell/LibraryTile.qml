import QtQuick
import Hearth.Design
import Hearth.Shell

// The last tile of the recent row: the way into the library.
Rectangle {
    id: root

    required property Metrics metrics
    property int count: 0
    property bool focused: false

    radius: metrics.radiusLarge
    color: Tokens.bgRaised

    Column {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.margins: root.metrics.space4

        UiText {
            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Heading
            elide: Text.ElideRight
            text: qsTr("Library")
        }

        UiText {
            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Label
            color: Tokens.textTertiary
            text: Strings.gameCount(root.count)
        }
    }

    FocusRing {
        visible: root.focused
        metrics: root.metrics
        targetRadius: root.radius
    }
}
