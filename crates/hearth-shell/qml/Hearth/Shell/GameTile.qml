import QtQuick
import QtQuick.Shapes
import Hearth.Design

// A game's tile: its cover, cropped square to fill it, or without one a
// flat tile in the game's key colour with its title. A launch that takes
// long shows a spinner over a scrim.
Rectangle {
    id: root

    required property Metrics metrics
    required property string name
    // Negative for a game without a key colour yet, whose tile is neutral.
    required property int hue
    // Empty for a game without a cover.
    property url cover
    // The size a cover much larger than the tile is read at.
    property alias coverSize: art.sourceSize
    property bool focused: false
    property bool paused: false
    property bool spinner: false
    property bool showsTitle: true
    // Width over height of the cover; 1 without one.
    readonly property real coverRatio: art.status === Image.Ready ? art.implicitWidth / Math.max(1, art.implicitHeight) : 1
    property int titleStyle: UiText.Heading

    onPausedChanged: {
        if (paused && !Motion.reduced)
            badgeGrowth.restart();
    }

    radius: metrics.radiusLarge
    color: hue < 0 ? Tokens.stroke : Qt.hsla(hue / 360, Tokens.keySaturation, Tokens.keyLightness, 1)

    Image {
        id: art

        visible: false
        source: root.cover
        asynchronous: true
        mipmap: true
    }

    // The cover fills the tile's rounded rectangle. A fill item is drawn at its
    // own size; the transform scales it to cover the tile, and centres it.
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

    UiText {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.margins: root.metrics.space4
        visible: root.showsTitle && root.cover.toString() === ""
        metrics: root.metrics
        textStyle: root.titleStyle
        text: root.name
        wrapMode: Text.Wrap
        maximumLineCount: 3
        elide: Text.ElideRight
    }

    Rectangle {
        x: root.metrics.space3
        y: root.metrics.space3
        visible: root.paused
        width: badge.implicitWidth + 2 * root.metrics.space3
        height: badge.implicitHeight + root.metrics.space1
        radius: root.metrics.radiusSmall
        color: Tokens.accent

        SpringAnimation on scale {
            id: badgeGrowth

            running: false
            from: 0
            to: 1
            spring: Tokens.liftSpring
            damping: Tokens.liftDamping
            epsilon: Tokens.liftEpsilon
        }

        UiText {
            id: badge

            anchors.centerIn: parent
            metrics: root.metrics
            textStyle: UiText.Caption
            color: Tokens.textOnAccent
            text: qsTr("Paused")
        }
    }

    Rectangle {
        anchors.fill: parent
        radius: root.radius
        color: Tokens.scrim
        opacity: root.spinner ? 1 : 0
        visible: opacity > 0

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationBase
                easing.type: Tokens.easingEnter
            }
        }

        Spinner {
            anchors.centerIn: parent
            metrics: root.metrics
            color: Tokens.textPrimary
        }
    }

    FocusRing {
        visible: root.focused
        metrics: root.metrics
        targetRadius: root.radius
    }
}
