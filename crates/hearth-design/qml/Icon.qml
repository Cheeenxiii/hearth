import QtQuick
import QtQuick.Shapes
import Hearth.Design

// A Material Symbols icon by name, its path filled in `color`.
Item {
    id: root

    required property string name
    required property real size
    property color color

    implicitWidth: size
    implicitHeight: size

    // The icons' view box has its top at -viewBoxSize: the shape's origin
    // sits at the bottom left so that the path lands inside the item.
    Shape {
        y: root.size
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            readonly property real factor: root.size / Icons.viewBoxSize

            scale: Qt.size(factor, factor)
            fillColor: root.color
            fillRule: ShapePath.WindingFill
            strokeWidth: -1

            PathSvg {
                path: Icons.path(root.name)
            }
        }
    }
}
