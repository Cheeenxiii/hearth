pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Home's library: every game, as a grid under the status bar.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the grid has the focus, and its edges answer.
    property bool active: false

    readonly property real cellWidth: metrics.libraryTile + metrics.libraryGapX
    readonly property real cellHeight: metrics.libraryTile + metrics.libraryGapY
    readonly property int columns: metrics.libraryColumns(width)
    // The focus ring stays inside the clipped grid.
    readonly property real ringRoom: metrics.focusGap + metrics.focusRingWidth

    // The focused row stays fully visible, with part of the next row
    // showing below it when there is one.
    function followFocus() {
        const top = Math.floor(shell.libraryFocus / columns) * cellHeight;
        const bottom = top + cellHeight;
        const peek = metrics.libraryTile / 2;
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
        // Each cell carries one gap on its right, so the grid is shifted by
        // half a gap to centre the tiles themselves.
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.horizontalCenterOffset: root.metrics.libraryGapX / 2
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
        transform: Nudge {
            id: nudge

            metrics: root.metrics
        }

        Behavior on scroll {
            SpringAnimation {
                spring: Tokens.scrollSpring
                damping: Tokens.scrollDamping
            }
        }

        delegate: Item {
            id: cell

            required property int index
            required property string name
            required property int hue
            required property url cover
            readonly property bool focused: index === root.shell.libraryFocus

            width: root.cellWidth
            height: root.cellHeight

            GameTile {
                width: root.metrics.libraryTile
                height: root.metrics.libraryTile
                metrics: root.metrics
                name: cell.name
                hue: cell.hue
                cover: cell.cover
                paused: cell.index === root.shell.suspendedGame
                spinner: cell.index === root.shell.spinnerGame
                focused: cell.focused
            }

            UiText {
                y: root.metrics.libraryTile + root.metrics.space3
                width: root.metrics.libraryTile
                metrics: root.metrics
                textStyle: UiText.Label
                bold: cell.focused
                color: cell.focused ? Tokens.textPrimary : Tokens.textSecondary
                elide: Text.ElideRight
                text: cell.name
            }
        }
    }

    // Empty: text only. The button to the help page on preparing a drive
    // comes with that page.
    Column {
        anchors.centerIn: parent
        visible: root.shell.rowCount() === 0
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
