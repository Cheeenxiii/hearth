import QtQuick
import Hearth.Design

// A player's picture on a disc, as wide as the item. Without a picture, or
// with one this version does not know, an icon takes its place.
Rectangle {
    id: root

    required property Metrics metrics
    // A name of the `Avatars` set; empty for none.
    property string avatar: ""
    // The Phosphor name of the icon that stands for a missing picture.
    property string icon: "user"
    property bool focused: false
    // Whether it has the mark of the current profile or picture.
    property bool marked: false
    // The colour of what is under it.
    property color surface: Tokens.bgBase
    readonly property url picture: Avatars.source(avatar)
    readonly property real pictureSize: width * metrics.avatarPicture

    implicitHeight: width
    radius: width / 2
    color: Tokens.stroke

    Image {
        anchors.centerIn: parent
        width: root.pictureSize
        height: root.pictureSize
        source: root.picture
        fillMode: Image.PreserveAspectFit
        asynchronous: true
        mipmap: true
    }

    Icon {
        anchors.centerIn: parent
        visible: root.picture.toString() === ""
        size: root.pictureSize
        name: root.icon
        color: Tokens.textPrimary
    }

    FocusRing {
        visible: root.focused
        metrics: root.metrics
        targetRadius: root.radius
        surface: root.surface
    }

    Rectangle {
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.margins: -border.width
        visible: root.marked
        width: root.metrics.playerDot + 2 * border.width
        height: width
        radius: width / 2
        color: Tokens.accent
        border.color: root.surface
        border.width: root.metrics.focusGap

        Icon {
            anchors.centerIn: parent
            size: root.metrics.chevronSize
            name: "check"
            color: Tokens.textOnAccent
        }
    }
}
