import QtQuick
import Hearth.Design
import Hearth.Shell

// The last tile of the recent row: the way into the library. Its name
// shows above it while it is focused.
Rectangle {
    id: root

    required property Metrics metrics
    property int count: 0
    property bool focused: false

    radius: metrics.radiusLarge
    color: Tokens.bgRaised

    Icon {
        anchors.left: parent.left
        anchors.top: parent.top
        anchors.margins: root.metrics.space4
        size: root.metrics.iconSize
        name: "squares-four"
        color: Tokens.textSecondary
    }

    UiText {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.margins: root.metrics.space4
        metrics: root.metrics
        textStyle: UiText.Heading
        elide: Text.ElideRight
        text: Strings.gameCount(root.count)
    }

    FocusRing {
        visible: root.focused
        metrics: root.metrics
        targetRadius: root.radius
    }
}
