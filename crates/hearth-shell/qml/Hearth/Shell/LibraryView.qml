pragma ComponentBehavior: Bound

import QtQml.Models
import QtQuick
import Hearth.Design
import Hearth.Shell

// Home's library: the games or the apps, as a grid under the status bar and
// the tabs, with the title of the focused one on the line of the hints.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the focused tile is drawn focused.
    required property bool showsFocus
    // The left edge of the hints, whose line the title is on.
    required property real hintsLeft
    // Whether the grid has the focus, and its edges answer.
    property bool active: false
    required property FirstFinger finger

    readonly property int columns: metrics.libraryColumns(width)
    readonly property real tile: metrics.libraryTileWidth(width)
    readonly property real cellWidth: tile + metrics.libraryGap
    readonly property real cellHeight: tile + metrics.libraryGap
    // The focus ring stays inside the clipped grid, around a tile grown.
    readonly property real ringRoom: (metrics.focusGap + metrics.focusRingWidth) * Tokens.launchScale + tile * (Tokens.launchScale - 1) / 2
    // From the top of the first row to the bottom of the last, with the room
    // for their rings.
    readonly property real gridLength: Math.ceil(grid.count / columns) * cellHeight - metrics.libraryGap + 2 * ringRoom
    readonly property real lastScroll: Math.max(0, gridLength - grid.height)
    readonly property bool tabbed: shell.libraryTabs.length > 1
    // What stays behind fades while a game takes the screen.
    readonly property real restOpacity: shell.launchedGame >= 0 ? Tokens.launchDimLevel : 1

    // The focused row stays fully visible, with part of the next row
    // showing below it when there is one.
    function followFocus() {
        if (shell.focusHidden)
            return;
        const top = Math.floor(shell.libraryFocus / columns) * cellHeight;
        const bottom = top + tile + 2 * ringRoom;
        const peek = metrics.libraryGap + tile / 2;
        let target = grid.scroll;
        if (bottom + peek - target > grid.height)
            target = bottom + peek - grid.height;
        if (top - target < 0)
            target = top;
        grid.scroll = Math.min(target, lastScroll);
    }

    // A game imported before the focused one may add a grid row.
    onLastScrollChanged: Qt.callLater(followFocus)
    onColumnsChanged: shell.setLibraryColumns(columns)
    Component.onCompleted: shell.setLibraryColumns(columns)

    Connections {
        target: root.shell

        function onLibraryFocusChanged() {
            root.followFocus();
        }

        // A press shows the focus again; a scroll that ends stays there.
        function onFocusHiddenChanged() {
            if (!root.shell.touchActs)
                root.followFocus();
        }

        function onLibraryTabChanged() {
            root.followFocus();
        }
    }

    Tabs {
        visible: root.tabbed
        x: root.metrics.marginX
        y: root.metrics.tabBarTop
        width: parent.width - 2 * x
        opacity: root.restOpacity
        shell: root.shell
        metrics: root.metrics
        labels: root.shell.libraryTabs.map(tab => tab === Shell.AppsTab ? qsTr("Apps") : qsTr("Games"))
        current: Math.max(0, root.shell.libraryTabs.indexOf(root.shell.libraryTab))
        takesTouch: root.active
        onTapped: (finger, index) => root.shell.touchTapped(finger, Shell.LibraryTabs, index)

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }
    }

    GridView {
        id: grid

        property real scroll: 0
        readonly property real shownScroll: contentY + topMargin
        property bool scrolled: false

        // The finger moves the grid from where it is, and leaves it there.
        function keepScroll() {
            scrolled = true;
            scroll = shownScroll;
            scrolled = false;
        }

        y: (root.tabbed ? root.metrics.tabbedContentTop : root.metrics.marginTop + root.metrics.statusBarHeight + root.metrics.space6) - root.ringRoom
        height: root.metrics.contentBottom - y
        anchors.left: parent.left
        anchors.leftMargin: root.metrics.marginX - root.ringRoom
        width: root.columns * root.cellWidth + 2 * root.ringRoom
        leftMargin: root.ringRoom
        topMargin: root.ringRoom
        bottomMargin: root.ringRoom - root.metrics.libraryGap
        clip: true
        interactive: root.active && root.finger.scrolls(grid)
        boundsBehavior: Flickable.StopAtBounds
        onInteractiveChanged: if (!interactive)
            cancelFlick()
        onMovementStarted: {
            keepScroll();
            root.shell.touchScrolled(Shell.LibraryGrid, false);
        }
        onMovementEnded: {
            keepScroll();
            if (!root.shell.touchActs)
                return;
            const top = Math.floor(root.shell.libraryFocus / root.columns) * root.cellHeight;
            root.shell.touchScrolled(Shell.LibraryGrid, top >= scroll && top + root.tile + 2 * root.ringRoom <= scroll + height);
        }
        model: SortFilterProxyModel {
            model: root.shell
            filters: ValueFilter {
                roleName: "app"
                value: root.shell.libraryTab === Shell.AppsTab
            }
        }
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
            enabled: !Motion.reduced && !grid.scrolled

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
            required property url cover
            readonly property bool launched: game === root.shell.launchedGame

            z: tile.focused || launched ? 1 : 0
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
                cover: cell.cover
                titleStyle: UiText.Label
                paused: cell.game === root.shell.suspendedGame && !cell.launched
                away: root.shell.awayGames.includes(cell.game)
                spinner: cell.game === root.shell.spinnerGame
                focused: root.showsFocus && cell.index === root.shell.libraryFocus

                Tap {
                    id: tap

                    metrics: root.metrics
                    enabled: root.active
                    onTapped: point => root.shell.touchTapped(point.id, Shell.LibraryGrid, cell.index)
                }

                transform: Lift {
                    target: tile
                    focused: tile.focused
                    touched: tap.pressed
                    launched: cell.launched
                    focusScale: Tokens.tileFocusScale
                }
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

    Rectangle {
        anchors.bottom: grid.bottom
        width: parent.width
        height: root.metrics.hintFade
        visible: grid.shownScroll < root.lastScroll - 1
        gradient: Gradient {
            GradientStop {
                position: 0
                color: Qt.alpha(Tokens.bgBase, 0)
            }
            GradientStop {
                position: 1
                color: Tokens.bgBase
            }
        }
    }

    ScrollIndicator {
        x: root.width - root.metrics.marginX + root.metrics.space4
        y: grid.y
        height: grid.height
        metrics: root.metrics
        total: root.gridLength
        shown: grid.height
        from: grid.shownScroll
    }

    UiText {
        x: root.metrics.marginX
        y: root.height - root.metrics.marginBottom - (root.metrics.glyphSize + height) / 2
        width: root.hintsLeft - root.metrics.space5 - x
        metrics: root.metrics
        textStyle: UiText.Label
        elide: Text.ElideRight
        text: root.shell.libraryOpen ? root.shell.titleName(root.shell.libraryGame) : ""
        opacity: root.restOpacity

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }
    }
}
