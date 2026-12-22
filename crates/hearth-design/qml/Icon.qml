import QtQuick
import QtQuick.Shapes
import Hearth.Design

// A Phosphor icon by name, its path filled in `color`.
Item {
    id: root

    required property string name
    required property real size
    property color color

    implicitWidth: size
    implicitHeight: size

    Shape {
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            readonly property real factor: root.size / Icons.viewBoxSize

            scale: Qt.size(factor, factor)
            fillColor: root.color
            // The curve renderer of Qt 6.8 drops the last part of some icons
            // under the winding rule. No Phosphor icon in the design system
            // overlaps itself, so both rules fill the same shape.
            fillRule: ShapePath.OddEvenFill
            strokeWidth: -1

            PathSvg {
                path: Icons.path(root.name)
            }
        }
    }
}
