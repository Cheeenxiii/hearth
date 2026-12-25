import QtQuick
import QtQuick.Shapes
import Hearth.Design

// A game's tile: its cover, whole on a blurred ground of its own colours unless
// it is nearly square, or without one a plain tile with its title. A launch that
// takes long shows a spinner over a scrim.
Rectangle {
    id: root

    required property Metrics metrics
    required property string name
    // Empty for a game without a cover.
    property url cover
    // The longest side a larger cover is read at. The same for every tile of
    // a window by default, so that they share one reading of a cover.
    property real coverSize: 2 * metrics.homeTile
    property bool focused: false
    property bool paused: false
    property bool spinner: false
    property bool showsTitle: true
    property int titleStyle: UiText.Title
    // Whether the cover is on its way.
    readonly property bool loading: art.status === Image.Loading

    onPausedChanged: {
        if (paused && !Motion.reduced)
            badgeGrowth.restart();
    }

    radius: metrics.radiusLarge
    color: Tokens.stroke

    Image {
        id: art

        // Without a size, a cover would be read whole.
        readonly property url wanted: sourceSize.width > 0 ? root.cover : ""
        // Whether there is a cover to draw, an earlier reading included.
        readonly property bool drawn: implicitWidth > 0 && status !== Image.Error

        // Read again at another size, a cover stays until the new reading is
        // there; another game's goes at once.
        onWantedChanged: {
            source = "";
            source = wanted;
        }

        visible: false
        sourceSize: Qt.size(root.coverSize, root.coverSize)
        retainWhileLoading: true
        asynchronous: true
        mipmap: true
    }

    // The middle of the cover on a few pixels, which blur once enlarged: no
    // second reading, and no effect to draw at each frame.
    ShaderEffectSource {
        id: blurred

        readonly property real side: Math.min(art.width, art.height)

        visible: false
        sourceItem: art.drawn && !whole.fills ? art : null
        sourceRect: Qt.rect((art.width - side) / 2, (art.height - side) / 2, side, side)
        textureSize: Qt.size(8, 8)
    }

    Shape {
        anchors.fill: parent
        visible: blurred.sourceItem !== null
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            strokeWidth: -1
            fillItem: blurred
            fillTransform: PlanarTransform.fromScale(root.width / blurred.textureSize.width, root.height / blurred.textureSize.height)

            PathRectangle {
                width: root.width
                height: root.height
                radius: root.radius
            }
        }
    }

    Rectangle {
        anchors.fill: parent
        visible: blurred.sourceItem !== null
        radius: root.radius
        color: Tokens.scrimLight
    }

    // A fill item is drawn at its own size; the transform scales it to the
    // tile, and centres it.
    Shape {
        anchors.fill: parent
        visible: art.drawn
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            id: whole

            readonly property real across: root.width / Math.max(1, art.width)
            readonly property real down: root.height / Math.max(1, art.height)
            readonly property bool fills: Math.min(across, down) >= Tokens.coverFillShare * Math.max(across, down)
            readonly property real fill: fills ? Math.max(across, down) : Math.min(across, down)
            readonly property real left: (root.width - art.width * fill) / 2
            readonly property real top: (root.height - art.height * fill) / 2

            strokeWidth: -1
            fillItem: art
            fillTransform: PlanarTransform.fromAffineMatrix(fill, 0, 0, fill, left, top)

            PathRectangle {
                x: Math.max(0, whole.left)
                y: Math.max(0, whole.top)
                width: root.width - 2 * x
                height: root.height - 2 * y
                radius: Math.max(0, root.radius - x - y)
            }
        }
    }

    // The title in the largest style that holds it whole, or in the smallest.
    Item {
        anchors.fill: parent
        anchors.margins: root.metrics.narrow ? root.metrics.space2 : root.metrics.space4
        anchors.topMargin: root.paused ? pausedBadge.y + pausedBadge.height : anchors.margins

        Repeater {
            id: titles

            model: root.showsTitle && root.cover.toString() === "" ? UiText.Caption - root.titleStyle + 1 : 0

            UiText {
                id: title

                required property int index
                readonly property bool smallest: textStyle === UiText.Caption
                readonly property bool fits: smallest || !truncated && contentWidth <= width
                // Whether a larger one is taken.
                readonly property bool passed: index > 0 && (titles.itemAt(index - 1).passed || titles.itemAt(index - 1).fits)

                anchors.fill: parent
                visible: fits && !passed
                metrics: root.metrics
                textStyle: root.titleStyle + index
                text: root.name
                horizontalAlignment: Text.AlignHCenter
                // Only the smallest breaks a word.
                wrapMode: smallest ? Text.Wrap : Text.WordWrap
                maximumLineCount: 3
                elide: Text.ElideRight
            }
        }
    }

    Rectangle {
        id: pausedBadge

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
