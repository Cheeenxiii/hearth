import QtQuick
import QtQuick.Shapes
import Hearth.Design

// A picture or a clip of the album, in the shape of a television whatever the
// shape of the picture, which is cut at its edges.
Rectangle {
    id: root

    required property Metrics metrics
    // Empty for one whose small picture is lost.
    property url picture
    property bool moving: false
    // Whether tiles are being picked, and this one is.
    property bool picking: false
    property bool picked: false
    property bool focused: false

    radius: metrics.radiusMedium
    color: Tokens.stroke

    Image {
        id: art

        visible: false
        source: root.picture
        asynchronous: true
        mipmap: true
    }

    Shape {
        anchors.fill: parent
        visible: art.status === Image.Ready
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            readonly property real fill: Math.max(root.width / Math.max(1, art.implicitWidth), root.height / Math.max(1, art.implicitHeight))

            strokeWidth: -1
            fillItem: art
            fillTransform: PlanarTransform.fromAffineMatrix(fill, 0, 0, fill, (root.width - art.implicitWidth * fill) / 2, (root.height - art.implicitHeight * fill) / 2)

            PathRectangle {
                width: root.width
                height: root.height
                radius: root.radius
            }
        }
    }

    Rectangle {
        anchors.left: parent.left
        anchors.bottom: parent.bottom
        anchors.margins: root.metrics.space3
        visible: root.moving
        width: root.metrics.playerDot
        height: width
        radius: root.metrics.radiusSmall
        color: Tokens.bgElevated

        Icon {
            anchors.centerIn: parent
            size: root.metrics.chevronSize
            name: "play"
            color: Tokens.textPrimary
        }
    }

    Rectangle {
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.margins: root.metrics.space3
        visible: root.picking
        width: root.metrics.playerDot
        height: width
        radius: height / 2
        color: root.picked ? Tokens.accent : Tokens.bgElevated
        border.width: root.picked ? 0 : root.metrics.calloutLineLit
        border.color: Tokens.textPrimary

        Icon {
            anchors.centerIn: parent
            visible: root.picked
            size: root.metrics.chevronSize
            name: "check"
            color: Tokens.textOnAccent
        }
    }

    FocusRing {
        visible: root.focused
        metrics: root.metrics
        targetRadius: root.radius
    }
}
