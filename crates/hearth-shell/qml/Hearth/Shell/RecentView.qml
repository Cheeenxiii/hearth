pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Home's recent view, laid out from the bottom: the system row, the recent
// row (the suspended game first, the Library tile last) and, above it, the
// focused game's title.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the view has the focus, and its edges answer.
    property bool active: false

    readonly property int tiles: shell.recentGames.length + 1
    readonly property int focusIndex: shell.recentFocus
    readonly property int focusedGame: focusIndex < shell.recentGames.length ? shell.recentGames[focusIndex] : -1
    readonly property real systemRowTop: height - metrics.systemRowBottom - metrics.systemButton
    readonly property real rowTop: systemRowTop - metrics.homeRowGap - metrics.homeTile
    readonly property real step: metrics.homeTile + metrics.homeTileGap
    // Tiles that fit whole between the margins.
    readonly property int fit: Math.max(1, Math.floor((width - 2 * metrics.marginX + metrics.homeTileGap) / step))
    // The tile at `marginX`. The row scrolls by whole tiles, so a tile
    // always starts at `marginX`; the margin, wider than the gap, shows the
    // edge of the tile beyond on each side the row can scroll to.
    property int first: 0
    property real scroll: first * step

    // Scrolls as little as keeps the focused tile between the margins.
    function followFocus() {
        let target = first;
        if (focusIndex < target)
            target = focusIndex;
        else if (focusIndex >= target + fit)
            target = focusIndex - fit + 1;
        first = Math.max(0, Math.min(target, tiles - fit));
    }

    function label(button) {
        switch (button) {
        case Shell.LibraryButton:
            return qsTr("Library");
        default:
            return "";
        }
    }

    function icon(button) {
        switch (button) {
        case Shell.LibraryButton:
            return "grid_view";
        default:
            return "";
        }
    }

    onFocusIndexChanged: followFocus()
    onFitChanged: followFocus()
    onTilesChanged: followFocus()
    Behavior on scroll {
        SpringAnimation {
            spring: Tokens.scrollSpring
            damping: Tokens.scrollDamping
        }
    }

    Column {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.leftMargin: root.metrics.marginX
        anchors.rightMargin: root.metrics.marginX
        y: root.rowTop - root.metrics.space4 - height

        UiText {
            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Display
            elide: Text.ElideRight
            text: root.focusedGame >= 0 ? root.shell.titleName(root.focusedGame) : qsTr("Library")
        }

        UiText {
            width: parent.width
            visible: root.focusedGame < 0
            metrics: root.metrics
            textStyle: UiText.Label
            color: Tokens.textSecondary
            text: Strings.gameCount(root.shell.rowCount())
        }
    }

    Row {
        x: root.metrics.marginX - root.scroll
        y: root.rowTop
        spacing: root.metrics.homeTileGap
        transform: Nudge {
            id: rowNudge

            metrics: root.metrics
        }

        Repeater {
            model: root.tiles

            delegate: Item {
                id: slot

                required property int index
                readonly property bool focused: index === root.focusIndex && !root.shell.systemRowFocused
                readonly property int game: index < root.shell.recentGames.length ? root.shell.recentGames[index] : -1

                width: root.metrics.homeTile
                height: root.metrics.homeTile

                GameTile {
                    anchors.fill: parent
                    visible: slot.game >= 0
                    metrics: root.metrics
                    name: slot.game >= 0 ? root.shell.titleName(slot.game) : ""
                    hue: slot.game >= 0 ? root.shell.titleHue(slot.game) : 0
                    cover: slot.game >= 0 ? root.shell.titleCover(slot.game) : ""
                    paused: slot.game >= 0 && slot.game === root.shell.suspendedGame
                    spinner: slot.game >= 0 && slot.game === root.shell.spinnerGame
                    focused: slot.focused
                }

                LibraryTile {
                    anchors.fill: parent
                    visible: slot.game < 0
                    metrics: root.metrics
                    count: root.shell.rowCount()
                    focused: slot.focused
                }
            }
        }
    }

    Row {
        anchors.horizontalCenter: parent.horizontalCenter
        y: root.systemRowTop
        spacing: root.metrics.systemButtonGap
        transform: Nudge {
            id: systemNudge

            metrics: root.metrics
        }

        Repeater {
            model: root.shell.systemButtons

            delegate: SystemButton {
                required property int index
                required property int modelData

                metrics: root.metrics
                icon: root.icon(modelData)
                label: root.label(modelData)
                focused: root.shell.systemRowFocused && index === root.shell.systemFocus
            }
        }
    }

    Connections {
        target: root.shell
        enabled: root.active

        function onBoundaryReached(direction) {
            (root.shell.systemRowFocused ? systemNudge : rowNudge).play(direction);
        }
    }
}
