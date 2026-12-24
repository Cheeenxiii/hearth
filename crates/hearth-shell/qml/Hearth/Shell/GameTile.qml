import QtQuick
import QtQuick.Shapes
import Hearth.Design

// A game's tile: its cover, cropped square to fill it, or without one a
// plain tile with its title. A launch that takes long shows a spinner over a
// scrim.
Rectangle {
    id: root

    required property Metrics metrics
    required property string name
    // Empty for a game without a cover.
    property url cover
    // The part of the cover that shows, in shares of its size.
    property rect coverPart: Qt.rect(0, 0, 1, 1)
    // The longest side a larger cover is read at. The same for every tile of
    // a window by default, so that they share one reading of a cover: at twice
    // the side of home's tiles, a cover up to twice as long as wide is still
    // sharp once cropped.
    property real coverSize: 2 * metrics.homeTile
    property bool focused: false
    property bool paused: false
    property bool spinner: false
    property bool showsTitle: true
    // Width over height of what shows of the cover; 1 without one.
    readonly property real coverRatio: art.drawn ? art.partWidth / art.partHeight : 1
    property int titleStyle: UiText.Heading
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

        readonly property real partWidth: Math.max(1, implicitWidth * root.coverPart.width)
        readonly property real partHeight: Math.max(1, implicitHeight * root.coverPart.height)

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

    // The cover fills the tile's rounded rectangle. A fill item is drawn at its
    // own size; the transform scales it so that what shows of it covers the
    // tile, and centres it. The front of a box, which shows without its band,
    // keeps its top instead, where its title is.
    Shape {
        anchors.fill: parent
        visible: art.drawn
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            readonly property real fill: Math.max(root.width / art.partWidth, root.height / art.partHeight)
            readonly property bool isBox: root.coverPart.width < 1 || root.coverPart.height < 1
            readonly property real left: (root.width - art.partWidth * fill) / 2 - art.implicitWidth * root.coverPart.x * fill
            readonly property real top: (isBox ? 0 : (root.height - art.partHeight * fill) / 2) - art.implicitHeight * root.coverPart.y * fill

            strokeWidth: -1
            fillItem: art
            fillTransform: PlanarTransform.fromAffineMatrix(fill, 0, 0, fill, left, top)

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
