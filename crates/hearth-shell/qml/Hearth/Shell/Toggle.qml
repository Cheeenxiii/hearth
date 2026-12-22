import QtQuick
import Hearth.Design

// Whether a setting is on: the knob at the right, on an accent track.
Rectangle {
    id: root

    required property Metrics metrics
    required property bool on

    width: metrics.toggleWidth
    height: metrics.toggleHeight
    radius: height / 2
    color: on ? Tokens.accent : Tokens.strokeStrong

    Rectangle {
        anchors.verticalCenter: parent.verticalCenter
        x: root.on ? parent.width - width - root.metrics.space1 : root.metrics.space1
        width: height
        height: parent.height - 2 * root.metrics.space1
        radius: height / 2
        color: root.on ? Tokens.textOnAccent : Tokens.textSecondary
    }
}
