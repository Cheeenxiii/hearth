import QtQuick
import QtQuick.Shapes
import Hearth.Design

// Hearth's logo: the name, whose H is an arch with a flame in it. The only
// brand element, a picture and not text. Still by default; the boot scene sets how
// the flame stands and how far its light reaches.
Item {
    id: root

    required property Metrics metrics
    // The height of the H.
    property real size: metrics.wordmarkSize
    readonly property real factor: size / Logo.height

    // How the flame stands: from burning to embers, how much its tongues move,
    // and since when, in seconds.
    property real low: 0
    property real life: 0
    property real time: 0
    // Its size, from the hearth up.
    property real flameScale: 1
    property real flameOpacity: 1
    // How bright its light is, and how far it reaches on the arch and on the
    // letters, in heights of the H. Without a reach, all is lit.
    property real light: 1
    property real archReach: -1
    property real lettersReach: -1

    // The middle of the arch, where the flame is, in the units of the drawing.
    readonly property real hearthX: Logo.middle(size)

    implicitWidth: Logo.width(size) * factor
    implicitHeight: size

    Accessible.role: Accessible.Graphic
    Accessible.name: "Hearth"

    component Lit: Shape {
        id: lit

        required property string part
        required property real reach

        preferredRendererType: Shape.CurveRenderer
        opacity: root.light
        visible: opacity > 0 && reach !== 0

        ShapePath {
            fillColor: Tokens.textPrimary
            fillGradient: lit.reach < 0 ? null : glow
            strokeWidth: -1

            PathSvg {
                path: Logo.path(root.size, lit.part)
            }
        }

        RadialGradient {
            id: glow

            centerX: root.hearthX
            centerY: Logo.height * 0.76
            focalX: centerX
            focalY: centerY
            centerRadius: Math.max(1, lit.reach * Logo.height)

            GradientStop {
                position: 0.5
                color: Tokens.textPrimary
            }
            GradientStop {
                position: 0.78
                color: Qt.alpha(Tokens.textPrimary, 0.36)
            }
            GradientStop {
                position: 1
                color: Qt.alpha(Tokens.textPrimary, 0)
            }
        }
    }

    Item {
        scale: root.factor
        transformOrigin: Item.TopLeft

        Lit {
            part: "arch"
            reach: root.archReach
        }

        Lit {
            part: "letters"
            reach: root.lettersReach
        }

        Shape {
            preferredRendererType: Shape.CurveRenderer
            opacity: root.flameOpacity
            visible: opacity > 0
            transform: Scale {
                origin.x: root.hearthX
                origin.y: Logo.height
                xScale: root.flameScale
                yScale: root.flameScale
            }

            ShapePath {
                fillColor: Logo.flameColor
                strokeWidth: -1

                PathSvg {
                    path: Logo.flame(root.size, root.low, root.life, root.time)
                }
            }
        }
    }
}
