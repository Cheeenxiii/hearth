import QtQuick
import Hearth.Design

// A player's number in a dot, as the status bar and controller notices
// show it.
Rectangle {
    id: root

    required property Metrics metrics
    required property int player

    width: metrics.playerDot
    height: metrics.playerDot
    radius: width / 2
    color: Tokens.accent

    UiText {
        anchors.centerIn: parent
        metrics: root.metrics
        textStyle: UiText.Caption
        bold: true
        color: Tokens.textOnAccent
        text: root.player
    }
}
