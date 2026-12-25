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
    // The longest side a larger cover is read at. The same for every tile of
    // a window by default, so that they share one reading of a cover: at twice
    // the side of home's tiles, a cover up to twice as long as wide is still
    // sharp once cropped.
    property real coverSize: 2 * metrics.homeTile
    property bool focused: false
    property bool paused: false
    // Whether the game is on a drive that is not connected.
    property bool away: false
    property bool spinner: false
    property bool showsTitle: true
    // Width over height of the cover; 1 without one.
    readonly property real coverRatio: art.drawn ? art.implicitWidth / Math.max(1, art.implicitHeight) : 1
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
    // own size; the transform scales it to cover the tile, and centres it.
    Shape {
        anchors.fill: parent
        visible: art.drawn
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
        anchors.fill: parent
        visible: root.away
        radius: root.radius
        color: Tokens.scrim

        Icon {
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.margins: root.metrics.space3
            name: "hard-drive"
            size: root.metrics.iconRow
            color: Tokens.textPrimary
        }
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
