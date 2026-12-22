import QtQuick
import QtQuick.Shapes
import Hearth.Design

// A player's picture, cut to a disc as wide as the item. Without a picture, or
// with one that cannot be read, an icon on a plain disc takes its place.
Rectangle {
    id: root

    required property Metrics metrics
    // The file of the picture; empty for none.
    property url picture
    // The Phosphor name of the icon that stands for a missing picture.
    property string icon: "user"
    property bool focused: false
    // Whether it has the mark of the current profile or picture.
    property bool marked: false
    // Whole pixels around the icon keep its edges even.
    readonly property int iconMargin: Math.round(width * (1 - metrics.avatarIcon) / 2)
    // The colour of what is under it.
    property color surface: Tokens.bgBase

    implicitHeight: width
    radius: width / 2
    // The picture covers the disc; until it is read, the disc holds its place.
    color: art.status === Image.Ready ? "transparent" : Tokens.stroke

    // Read at the size it shows.
    Image {
        id: art

        readonly property int side: Math.ceil(root.width * Screen.devicePixelRatio)

        visible: false
        source: side > 0 ? root.picture : ""
        sourceSize: Qt.size(side, side)
        asynchronous: true
    }

    // A fill item is drawn at its own size, which the transform brings to the
    // disc's.
    Shape {
        anchors.fill: parent
        visible: art.status === Image.Ready
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            readonly property real fill: root.width / Math.max(1, art.implicitWidth)

            strokeWidth: -1
            fillItem: art
            fillTransform: PlanarTransform.fromScale(fill, fill)

            PathRectangle {
                width: root.width
                height: root.height
                radius: root.radius
            }
        }
    }

    Icon {
        anchors.centerIn: parent
        visible: root.picture.toString() === "" || art.status === Image.Error
        size: root.width - 2 * root.iconMargin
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
