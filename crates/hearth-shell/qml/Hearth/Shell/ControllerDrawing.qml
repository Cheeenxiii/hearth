pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Shapes
import Hearth.Design
import Hearth.Shell

// The controller last used, one button lit. The drawing keeps the units of its
// file and is scaled as a whole.
Item {
    id: root

    // As `ShellController.controllerDrawing`.
    required property var drawing
    // The Controller.ControllerButton to light; -1 for none.
    required property int litButton
    // Whether the signs on the face buttons are known.
    required property bool showsSigns
    // In the units of the drawing, whose own strokes are of several widths.
    readonly property real strokeWidth: 5
    readonly property real factor: width / drawing.width

    function tone(value) {
        switch (value) {
        case Shell.WellTone:
            return Tokens.bgRaised;
        case Shell.CapTone:
            return Tokens.stroke;
        case Shell.BodyTone:
            return Tokens.bgElevated;
        case Shell.EdgeTone:
            return Tokens.textDisabled;
        case Shell.OutlineTone:
            return Tokens.textTertiary;
        case Shell.SignTone:
            return Tokens.textSecondary;
        default:
            return "transparent";
        }
    }

    height: width * drawing.height / drawing.width

    Item {
        x: -root.drawing.left * root.factor
        y: -root.drawing.top * root.factor
        scale: root.factor
        transformOrigin: Item.TopLeft

        Repeater {
            model: root.drawing.shapes

            delegate: Shape {
                id: shape

                required property var modelData
                readonly property bool lit: modelData.button >= 0 && modelData.button === root.litButton
                readonly property bool isSign: modelData.fill === Shell.SignTone || modelData.stroke === Shell.SignTone

                // What a lit button keeps in sight: its sign, or its top.
                readonly property bool isOnButton: isSign || modelData.fill === Shell.CapTone || modelData.fill === Shell.NoTone

                visible: root.showsSigns || !isSign || modelData.button < 0
                preferredRendererType: Shape.CurveRenderer

                ShapePath {
                    fillColor: shape.lit && shape.modelData.fill !== Shell.NoTone ? shape.isSign ? Tokens.textOnFocus : Tokens.focusFill : root.tone(shape.modelData.fill)
                    fillRule: ShapePath.OddEvenFill
                    strokeColor: shape.lit && shape.modelData.stroke !== Shell.NoTone ? shape.isOnButton ? Tokens.textOnFocus : Tokens.focusFill : root.tone(shape.modelData.stroke)
                    strokeWidth: shape.modelData.stroke === Shell.NoTone ? -1 : root.strokeWidth

                    PathSvg {
                        path: shape.modelData.path
                    }
                }
            }
        }
    }
}
