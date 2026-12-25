pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Home's library: the games or the apps, as a grid under the status bar and
// the tabs, with the title of the focused one on the line of the hints. On a
// narrow screen the rows make pages, and the title has a line of its own.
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
    // Where the grid must end, on a wide screen under the row that is cut.
    readonly property real gridRoom: (metrics.narrow ? metrics.libraryNameTop - metrics.space3 + ringRoom : metrics.contentBottom) - grid.y
    // The rows that show in full.
    readonly property int fullRows: Math.floor((gridRoom - 2 * ringRoom + metrics.libraryGap) / cellHeight)
    readonly property var platforms: shell.systems().filter(system => Strings.platform(system) !== "").sort((one, other) => Strings.platform(one).localeCompare(Strings.platform(other)))
    readonly property int pageRows: Math.max(1, fullRows)
    readonly property int pages: Math.ceil(grid.count / (columns * pageRows))
    readonly property int page: Math.floor(shell.libraryFocus / (columns * pageRows))
    readonly property bool tabbed: shell.libraryTabs.length > 1
    // What stays behind fades while a game takes the screen.
    readonly property real restOpacity: shell.launchedGame >= 0 ? Tokens.launchDimLevel : 1

    function tabLabel(tab) {
        switch (tab) {
        case Shell.FavouritesTab:
            return qsTr("Favourites");
        case Shell.RecentlyAddedTab:
            return qsTr("Recently added");
        case Shell.TwoScreensTab:
            //: The games made for a console with two screens.
            return qsTr("Two screens");
        case Shell.AppsTab:
            return qsTr("Apps");
        default:
            //: Every game, beside the tab of the apps.
            return shell.libraryApps > 0 ? qsTr("Games") : qsTr("All", "games");
        }
    }

    function reportGrid() {
        shell.setLibraryGrid(columns, fullRows);
    }

    // The focused row stays fully visible, with part of the next row
    // showing below it when there is one; or its page.
    function followFocus() {
        if (shell.focusHidden)
            return;
        if (metrics.narrow) {
            grid.scroll = page * pageRows * cellHeight;
            return;
        }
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
    onColumnsChanged: reportGrid()
    onFullRowsChanged: reportGrid()
    onPageRowsChanged: followFocus()
    onPlatformsChanged: shell.setPlatformOrder(platforms)
    Component.onCompleted: {
        reportGrid();
        shell.setPlatformOrder(platforms);
    }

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

        function onLetterReached(letter) {
            jump.letter = letter;
            jumpEnd.restart();
        }
    }

    Tabs {
        id: tabs

        visible: root.tabbed
        x: root.metrics.marginX
        y: root.metrics.tabBarTop
        width: parent.width - 2 * x - (sorting.visible ? sorting.width + root.metrics.space5 : 0)
        opacity: root.restOpacity
        shell: root.shell
        metrics: root.metrics
        labels: root.shell.libraryTabs.map(root.tabLabel)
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

    Row {
        id: sorting

        visible: root.shell.sortingOffered && root.shell.buttonLabels !== Controller.Remote
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        y: tabs.y + (tabs.height - height) / 2
        spacing: root.metrics.hintGlyphGap
        opacity: root.restOpacity

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }

        ControllerGlyph {
            anchors.verticalCenter: parent.verticalCenter
            place: Controller.TopButton
            buttonLabels: root.shell.buttonLabels
            size: root.metrics.glyphSize
            color: Tokens.textPrimary
        }

        Icon {
            anchors.verticalCenter: parent.verticalCenter
            visible: root.metrics.narrow
            size: root.metrics.iconSize
            name: "arrows-down-up"
            color: Tokens.textPrimary
        }

        UiText {
            anchors.verticalCenter: parent.verticalCenter
            metrics: root.metrics
            textStyle: UiText.Label
            visible: !root.metrics.narrow
            text: Strings.sortAndFilter
        }
    }

    UiText {
        visible: grid.count === 0
        x: root.metrics.marginX
        y: grid.y + root.ringRoom
        width: parent.width - 2 * x
        metrics: root.metrics
        wrapMode: Text.Wrap
        text: qsTr("No games match these filters.")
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

        y: (root.tabbed || root.metrics.narrow ? root.metrics.tabbedContentTop : root.metrics.marginTop + root.metrics.statusBarHeight + root.metrics.space6) - root.ringRoom
        height: root.metrics.narrow ? root.pageRows * root.cellHeight - root.metrics.libraryGap + 2 * root.ringRoom : root.gridRoom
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
        model: LibraryTab {
            sourceModel: root.shell
            order: root.shell.libraryOrder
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
        visible: !root.metrics.narrow && grid.shownScroll < root.lastScroll - 1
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

    // The letter that a jump reached, for a moment over the grid.
    Item {
        id: jump

        property string letter: ""

        x: 0
        y: grid.y
        width: parent.width
        height: grid.height
        visible: jumpEnd.running

        Timer {
            id: jumpEnd

            interval: Tokens.jumpLetterDuration
        }

        Rectangle {
            anchors.fill: parent
            color: Qt.alpha(Tokens.bgBase, 0.4)
        }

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
                text: jump.letter
            }
        }
    }

    ScrollIndicator {
        visible: !root.metrics.narrow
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
        y: root.metrics.narrow ? root.metrics.libraryNameTop : root.height - root.metrics.marginBottom - (root.metrics.glyphSize + height) / 2
        width: (root.metrics.narrow ? root.width - root.metrics.marginX : root.hintsLeft - root.metrics.space5) - x
        metrics: root.metrics
        textStyle: root.metrics.narrow ? UiText.Body : UiText.Label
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

    UiText {
        visible: root.metrics.narrow && root.pages > 1
        x: root.metrics.marginX
        y: root.height - root.metrics.marginBottom - (root.metrics.glyphSize + height) / 2
        metrics: root.metrics
        textStyle: UiText.Label
        color: Tokens.textSecondary
        //: The library, in pages: %1 is the one that shows, and %2 how many there are.
        text: qsTr("Page %1 of %2").arg(root.page + 1).arg(root.pages)
        opacity: root.restOpacity
    }
}
