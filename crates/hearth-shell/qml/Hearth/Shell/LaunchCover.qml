import QtQuick
import Hearth.Design
import Hearth.Shell

// The game that takes the screen: its cover leaves its tile for the centre of the
// screen while home goes black behind it, and comes past the player when the
// game is in front. It goes back the same way. Nothing waits for it: the game
// loads meanwhile, and the cover turns back from wherever it is.
Item {
    id: root

    required property Metrics metrics
    // The game that home gives way to; -1 for none.
    required property int launched
    // Whether it is in front.
    required property bool inFront
    // Gives the tile of a game in the view under this, or null.
    required property var tileOf
    // The game whose cover is not on its tile; -1 for none.
    property int game: -1
    // The game whose tile stays empty meanwhile.
    readonly property int away: Motion.reduced ? -1 : game
    // What shows the game.
    default property alias cover: cover.data

    // From the tile, 0, to the centre, 1.
    property real level: launched >= 0 || Motion.reduced ? 1 : 0
    // From the centre, 0, to the player, 1.
    property real opening: inFront && !Motion.reduced ? 1 : 0
    // Where the cover leaves from or goes back to, and its place.
    property Item tile: null
    property rect from: Qt.rect(0, 0, 0, 0)
    // Whether nothing shows of what is under it.
    readonly property bool covers: black.opacity === 1
    readonly property bool rested: launched < 0 && black.opacity === 0 && (level === 0 || Motion.reduced)

    function follow() {
        tile = tileOf(game);
        if (tile)
            from = tile.mapToItem(root, 0, 0, tile.width, tile.height);
    }

    onLaunchedChanged: {
        if (launched < 0)
            return;
        game = launched;
        follow();
    }
    onRestedChanged: {
        if (rested) {
            game = -1;
            tile = null;
        }
    }

    Behavior on level {
        enabled: !Motion.reduced

        SpringAnimation {
            spring: Tokens.panelSpring
            damping: Tokens.panelDamping
            epsilon: Tokens.liftEpsilon
        }
    }

    Behavior on opening {
        enabled: !Motion.reduced

        NumberAnimation {
            duration: Tokens.durationSlow
            easing.type: Tokens.easingMove
        }
    }

    // The row may have taken another order, and scrolls to it.
    FrameAnimation {
        running: root.game >= 0 && root.launched < 0
        onTriggered: root.follow()
    }

    Rectangle {
        id: black

        anchors.fill: parent
        visible: opacity > 0
        color: Tokens.screenBlack
        opacity: root.launched >= 0 ? 1 : 0

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }
    }

    Item {
        id: cover

        visible: root.game >= 0
        x: root.from.x + ((root.width - root.metrics.launchCover) / 2 - root.from.x) * root.level
        y: root.from.y + ((root.height - root.metrics.launchCover) / 2 - root.from.y) * root.level
        width: root.from.width + (root.metrics.launchCover - root.from.width) * root.level
        height: width
        scale: 1 + (Tokens.launchScale - 1) * root.opening
        opacity: Motion.reduced ? black.opacity : 1 - root.opening
    }
}
