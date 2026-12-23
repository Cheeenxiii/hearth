import QtQuick
import QtQuick.Shapes
import Hearth.Design

// From a callout to the button it is about: level, then straight to it, where
// it ends in a dot.
Shape {
    id: root

    required property Metrics metrics
    required property bool lit
    property real fromX
    property real fromY
    // Where it leaves the level.
    property real turnX
    property real toX
    property real toY
    readonly property color color: lit ? Tokens.focusRing : Tokens.textDisabled

    preferredRendererType: Shape.CurveRenderer
    z: lit ? 1 : 0

    ShapePath {
        strokeColor: root.color
        strokeWidth: root.lit ? root.metrics.calloutLineLit : root.metrics.calloutLine
        fillColor: "transparent"
        startX: root.fromX
        startY: root.fromY

        PathLine {
            x: root.turnX
            y: root.fromY
        }

        PathLine {
            x: root.toX
            y: root.toY
        }
    }

    Rectangle {
        x: root.toX - width / 2
        y: root.toY - height / 2
        width: root.metrics.calloutDot
        height: width
        radius: width / 2
        color: root.lit ? Tokens.focusRing : Tokens.textTertiary
    }
}
