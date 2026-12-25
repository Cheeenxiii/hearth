import QtQuick
import Hearth.Design
import Hearth.Shell

// The last tile of the recent row: the way into the library. Its name
// shows above it while it is focused.
Rectangle {
    id: root

    required property Metrics metrics
    property int games: 0
    property int apps: 0
    property bool focused: false
    // Whether the tile holds its icon alone.
    property bool small: false

    radius: metrics.radiusLarge
    color: Tokens.bgRaised

    Icon {
        x: root.small ? (parent.width - width) / 2 : root.metrics.space4
        y: root.small ? (parent.height - height) / 2 : root.metrics.space4
        size: root.metrics.iconSize
        name: "squares-four"
        color: Tokens.textPrimary
    }

    UiText {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        visible: !root.small
        anchors.margins: root.metrics.space4
        metrics: root.metrics
        textStyle: UiText.Heading
        wrapMode: Text.WordWrap
        maximumLineCount: 2
        elide: Text.ElideRight
        text: Strings.titleCount(root.games, root.apps)
    }

    FocusRing {
        visible: root.focused
        metrics: root.metrics
        targetRadius: root.radius
    }
}
