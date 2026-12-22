pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Home's library: the games that its filters let through, in the order of its
// sort, as a grid under the status bar and the screen's action.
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
    readonly property real captionHeight: metrics.space3 + metrics.labelLine + metrics.captionLine
    // The first row starts here; rows scroll out of view above it, and under
    // the hints.
    readonly property real gridTop: metrics.contentTop + metrics.glyphSize + 2 * metrics.space4
    readonly property real gridBottom: height - metrics.descriptionBottom
    // The rows that show whole at once, with their caption, clear of the fade
    // over the hints.
    readonly property int wholeRows: Math.max(1, 1 + Math.floor((gridBottom - metrics.hintFade - gridTop - tile - captionHeight) / cellHeight))

    function layOut() {
        shell.setLibraryGrid(columns, wholeRows);
    }

    onColumnsChanged: layOut()
    onWholeRowsChanged: layOut()
    Component.onCompleted: layOut()

    Connections {
        target: root.shell

        function onLibraryFocusChanged() {
            grid.followFocus();
        }
    }

    // The screen's action, in the header.
    Item {
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        y: root.metrics.contentTop
        width: action.width
        height: root.metrics.glyphSize

        HintBar {
            id: action

            anchors.bottomMargin: 0
            metrics: root.metrics
            buttonLabels: root.shell.buttonLabels
            hints: [
                {
                    button: HintBar.Action,
                    label: qsTr("Sort and filter")
                }
            ]
        }
    }

    GridView {
        id: grid

        // The row at the top, where the scroll settles: always a whole one.
        property int firstRow: 0
        property real scroll: firstRow * root.cellHeight
        // How far the scroll still is from there.
        readonly property real travel: Math.abs(firstRow * root.cellHeight - scroll)
        // The focus ring stays inside the clipped grid.
        readonly property real ringRoom: root.metrics.focusGap + root.metrics.focusRingWidth

        // Scrolls as little as shows the focused row whole, with the row before
        // it and as much as fits of the row after it.
        function followFocus() {
            const row = Math.floor(root.shell.libraryFocus / root.columns);
            const last = Math.floor(Math.max(0, count - 1) / root.columns);
            const firstFor = shown => Math.max(0, shown - root.wholeRows + 1);
            const settled = Math.min(Math.max(firstRow, firstFor(row + 1)), firstFor(last), Math.max(0, row - 1));
            firstRow = Math.max(settled, firstFor(row));
        }

        y: root.gridTop - topMargin
        height: root.gridBottom - y
        x: root.metrics.marginX - leftMargin
        width: root.columns * root.cellWidth + 2 * ringRoom
        leftMargin: ringRoom
        topMargin: root.metrics.space4
        clip: true
        interactive: false
        model: root.shell
        cellWidth: root.cellWidth
        cellHeight: root.cellHeight
        // The state has the focus; an item current here would also scroll.
        currentIndex: -1
        contentY: scroll - topMargin
        onCountChanged: followFocus()
        onWidthChanged: followFocus()
        onHeightChanged: followFocus()
        transform: Nudge {
            id: nudge

            metrics: root.metrics
        }

        Behavior on scroll {
            enabled: root.visible && !root.shell.reducedMotion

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
            required property real playSeconds
            required property var lastPlayed
            readonly property bool focused: root.showsFocus && index === root.shell.libraryFocus

            width: root.cellWidth
            height: root.cellHeight

            GameTile {
                width: root.tile
                height: root.tile
                metrics: root.metrics
                name: cell.name
                hue: cell.hue
                cover: cell.cover
                titleStyle: UiText.Label
                paused: cell.game === root.shell.suspendedGame
                spinner: cell.game === root.shell.spinnerGame
                focused: cell.focused
            }

            // The focused tile's caption: its title, which a tile without art
            // already shows inside it, and its play time.
            Column {
                y: root.tile + root.metrics.space3
                width: root.tile
                visible: cell.focused

                UiText {
                    width: parent.width
                    visible: cell.cover.toString() !== ""
                    metrics: root.metrics
                    textStyle: UiText.Label
                    elide: Text.ElideRight
                    text: cell.name
                }

                UiText {
                    metrics: root.metrics
                    textStyle: UiText.Caption
                    color: Tokens.textSecondary
                    text: Strings.played(cell.playSeconds, cell.lastPlayed !== undefined)
                }
            }
        }
    }

    // At rest a gap between two rows lies under the fade: only a row on its way
    // is faded, never the focus ring of the first one.
    EdgeFade {
        anchors.top: grid.top
        width: parent.width
        height: grid.topMargin
        surface: Tokens.bgBase
        opacity: Math.min(1, grid.travel / height)
    }

    EdgeFade {
        anchors.bottom: grid.bottom
        width: parent.width
        height: root.metrics.hintFade
        surface: Tokens.bgBase
        atBottom: true
    }

    ScrollIndicator {
        readonly property int rows: Math.ceil(grid.count / root.columns)

        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX - root.metrics.space4 - width
        y: root.gridTop
        height: root.gridBottom - root.metrics.hintFade - y
        metrics: root.metrics
        total: rows * root.cellHeight - root.metrics.libraryGapY + root.captionHeight
        shown: height
        from: Math.max(0, grid.scroll)
    }

    UiText {
        x: root.metrics.marginX
        y: root.gridTop
        visible: root.shell.libraryCount === 0
        metrics: root.metrics
        textStyle: UiText.Body
        text: qsTr("No games match these filters.")
    }

    // The letter a jump has reached, over the grid.
    Rectangle {
        anchors.top: grid.top
        anchors.bottom: grid.bottom
        width: parent.width
        visible: root.shell.jumpLetter !== ""
        color: Qt.alpha(Tokens.bgBase, 0.4)

        Rectangle {
            anchors.centerIn: parent
            width: root.metrics.jumpLetter
            height: width
            radius: root.metrics.radiusLarge
            color: Tokens.bgOverlay

            UiText {
                anchors.centerIn: parent
                metrics: root.metrics
                textStyle: UiText.Display
                text: root.shell.jumpLetter
            }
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
