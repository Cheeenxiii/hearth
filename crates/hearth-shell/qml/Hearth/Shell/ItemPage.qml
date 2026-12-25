import QtQuick
import Hearth.Design
import Hearth.Shell

// One thing: its cover, its name, a few facts, and what can be done with it on
// one line. Beside a large cover, or under a smaller one where the width does not
// leave them their place.
Item {
    id: root

    required property Metrics metrics
    required property string name
    property alias cover: art.cover
    property alias paused: art.paused
    property alias spinner: art.spinner
    // Whether the cover is on its way elsewhere, and leaves its place empty.
    property bool away: false
    property alias facts: words.facts
    // Those of an ActionRow.
    property alias action: actions.action
    property alias icon: actions.icon
    property alias others: actions.others
    property alias focusIndex: actions.focusIndex
    readonly property alias tile: art

    // The line of actions meets an edge.
    function nudge(direction: int) {
        push.play(direction);
    }

    GameTile {
        id: art

        visible: !root.away
        x: root.metrics.marginX
        y: root.metrics.itemTop
        width: root.metrics.itemCover
        height: width
        coverSize: Math.max(2 * root.metrics.homeTile, width)
        metrics: root.metrics
        name: root.name
        showsTitle: false
    }

    TitleWords {
        id: words

        readonly property real beside: root.metrics.itemBeside ? root.metrics.space6 + actions.height : 0

        anchors.left: art.right
        anchors.leftMargin: root.metrics.itemBeside ? root.metrics.space7 : root.metrics.space5
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        y: art.y + (art.height - height - beside) / 2
        metrics: root.metrics
        nameStyle: root.metrics.itemBeside ? UiText.Display : UiText.Title
        nameLines: root.metrics.itemBeside ? 2 : linesIn(art.height + 2 * root.metrics.space4)
        name: root.name
    }

    ActionRow {
        id: actions

        x: root.metrics.itemBeside ? words.x : root.metrics.marginX
        y: root.metrics.itemBeside ? words.y + words.height + root.metrics.space6 : art.y + art.height + root.metrics.space5
        metrics: root.metrics
        transform: Nudge {
            id: push

            metrics: root.metrics
        }
    }
}
