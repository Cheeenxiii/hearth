pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Home's library: every game, as a grid under the status bar.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the focused tile is drawn focused.
    required property bool showsFocus
    // Whether the grid has the focus, and its edges answer.
    property bool active: false

    readonly property int columns: metrics.libraryColumns(width)
    readonly property real tile: metrics.libraryTileWidth(width)
    readonly property real cellWidth: tile + metrics.libraryGapX
    readonly property real cellHeight: tile + metrics.libraryGapY
    // The focus ring stays inside the clipped grid, around a tile grown.
    readonly property real ringRoom: (metrics.focusGap + metrics.focusRingWidth) * Tokens.launchScale + tile * (Tokens.launchScale - 1) / 2
    // What stays behind fades while a game takes the screen.
    readonly property real restOpacity: shell.launchedGame >= 0 ? Tokens.launchDimLevel : 1

    // The focused row stays fully visible, with part of the next row
    // showing below it when there is one.
    function followFocus() {
        const top = Math.floor(shell.libraryFocus / columns) * cellHeight;
        const bottom = top + cellHeight;
        const peek = tile / 2;
        let target = grid.scroll;
        if (bottom + peek - target > grid.height)
            target = bottom + peek - grid.height;
        if (top - target < 0)
            target = top;
        grid.scroll = Math.max(0, Math.min(target, grid.contentHeight - grid.height));
    }

    onColumnsChanged: shell.setLibraryColumns(columns)
    Component.onCompleted: shell.setLibraryColumns(columns)

    Connections {
        target: root.shell

        function onLibraryFocusChanged() {
            root.followFocus();
        }
    }

    GridView {
        id: grid

        property real scroll: 0

        anchors.top: parent.top
        anchors.bottom: parent.bottom
        anchors.topMargin: root.metrics.marginTop + root.metrics.statusBarHeight + root.metrics.space6 - root.ringRoom
        anchors.left: parent.left
        anchors.leftMargin: root.metrics.marginX - root.ringRoom
        width: root.columns * root.cellWidth + 2 * root.ringRoom
        leftMargin: root.ringRoom
        topMargin: root.ringRoom
        clip: true
        interactive: false
        model: root.shell
        cellWidth: root.cellWidth
        cellHeight: root.cellHeight
        currentIndex: root.shell.libraryFocus
        highlightFollowsCurrentItem: false
        contentY: scroll - topMargin
        // A game imported before the focused one may add a grid row.
        onContentHeightChanged: root.followFocus()
        transform: Nudge {
            id: nudge

            metrics: root.metrics
        }

        Behavior on scroll {
            enabled: !Motion.reduced

            SpringAnimation {
                spring: Tokens.scrollSpring
                damping: Tokens.scrollDamping
            }
        }

        delegate: Item {
            id: cell

            required property int index
            required property int game
            required property string name
            required property int hue
            required property url cover
            readonly property bool focused: root.showsFocus && index === root.shell.libraryFocus
            readonly property bool launched: game === root.shell.launchedGame

            z: focused || launched ? 1 : 0
            opacity: launched ? 1 : root.restOpacity
            width: root.cellWidth
            height: root.cellHeight

            Behavior on opacity {
                NumberAnimation {
                    duration: Tokens.durationSlow
                    easing.type: Tokens.easingMove
                }
            }

            GameTile {
                id: tile

                width: root.tile
                height: root.tile
                metrics: root.metrics
                name: cell.name
                hue: cell.hue
                cover: cell.cover
                titleStyle: UiText.Label
                paused: cell.game === root.shell.suspendedGame && !cell.launched
                spinner: cell.game === root.shell.spinnerGame
                focused: cell.focused
                transform: Lift {
                    id: lift

                    target: tile
                    focused: cell.focused
                    launched: cell.launched
                    focusScale: Tokens.tileFocusScale
                }
            }

            // The focused tile's caption: its title, which a tile without art
            // already shows inside it. The play time line comes with play
            // time in the view.
            UiText {
                y: root.tile * (1 + lift.level) / 2 + root.metrics.space3
                width: root.tile
                visible: cell.focused && cell.cover.toString() !== ""
                metrics: root.metrics
                textStyle: UiText.Label
                elide: Text.ElideRight
                text: cell.name
            }
        }
    }

    // Empty: text only.
    Column {
        anchors.centerIn: parent
        visible: root.shell.libraryGames === 0
        spacing: root.metrics.space4

        UiText {
            anchors.horizontalCenter: parent.horizontalCenter
            metrics: root.metrics
            textStyle: UiText.Title
            text: qsTr("No games yet")
        }

        UiText {
            anchors.horizontalCenter: parent.horizontalCenter
            width: Math.min(implicitWidth, root.metrics.readingWidth)
            metrics: root.metrics
            color: Tokens.textSecondary
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            text: qsTr("Copy your games onto a USB drive, then plug it into the console.")
        }
    }

    Connections {
        target: root.shell
        enabled: root.active

        function onBoundaryReached(direction) {
            nudge.play(direction);
        }
    }
}
