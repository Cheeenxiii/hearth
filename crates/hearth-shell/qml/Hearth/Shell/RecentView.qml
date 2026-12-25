pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Home's recent view, laid out from the bottom: the system row, the recent
// row (the suspended game first, then the other games, then empty slots or
// the Library tile) and, above it, the title of the focused tile. On a narrow
// screen the row is small under the focused title, and the system buttons are
// on the line of the hints.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the focused tile or button is drawn focused.
    required property bool showsFocus
    // Whether the view has the focus, and its edges answer.
    property bool active: false
    property bool takesTouch: false
    required property FirstFinger finger

    // Whether a button has the focus, of the system row or the profile button,
    // rather than the recent row.
    readonly property bool inSystemRow: shell.systemFocus !== Shell.NoButton
    readonly property int tiles: shell.recentSlots
    readonly property int focusIndex: shell.recentFocus
    readonly property int focusedGame: !inSystemRow && focusIndex < shell.recentGames.length ? shell.recentGames[focusIndex] : -1
    readonly property bool libraryFocused: !inSystemRow && shell.libraryTile && focusIndex === tiles - 1
    readonly property real systemRowTop: metrics.narrow ? height - metrics.marginBottom - (metrics.glyphSize + metrics.homeButton) / 2 : height - metrics.systemRowBottom - metrics.homeButton
    readonly property real tile: metrics.recentTile
    readonly property real rowTop: metrics.narrow ? metrics.homeTop + metrics.homeTile + metrics.space5 : systemRowTop - metrics.homeRowGap - tile
    readonly property real step: tile + metrics.homeTileGap
    readonly property real tileRadius: metrics.narrow ? metrics.radiusMedium : metrics.radiusLarge
    // Whether the backdrop and every cover are loaded, or cannot be.
    readonly property bool ready: loadingCovers === 0 && !backdrop.loading
    // Whether a picture is behind the view.
    readonly property bool overPicture: shell.themeOpacity(shell.themeIndex) > 0
    // Tiles that fit whole between the margins.
    readonly property int fit: Math.max(1, Math.floor((width - 2 * metrics.marginX + metrics.homeTileGap) / step))
    // The tile at `marginX`. The row scrolls by whole tiles, so a tile
    // always starts at `marginX`; the margin, wider than the gap, shows the
    // edge of the tile beyond on each side the row can scroll to.
    property int first: 0
    property real scroll: 0
    property bool scrolled: false
    readonly property real restScroll: first * step
    property int loadingCovers: 0
    // The game whose cover is away from its tile; -1 for none.
    required property int away

    // The tile that shows `game`, or null.
    function tileOf(game: int): Item {
        const index = shell.recentGames.indexOf(game);
        return metrics.narrow && index === focusIndex ? title.item?.tileOf(game) ?? null : slots.itemAt(index)?.tile ?? null;
    }

    // Scrolls as little as keeps the focused tile between the margins.
    function followFocus() {
        if (shell.focusHidden)
            return;
        let target = first;
        if (focusIndex < target)
            target = focusIndex;
        else if (focusIndex >= target + fit)
            target = focusIndex - fit + 1;
        first = Math.max(0, Math.min(target, tiles - fit));
    }

    // The finger moves the row from where it is.
    function followFinger() {
        keepScroll();
        shell.touchScrolled(Shell.RecentRow, false);
    }

    function keepScroll() {
        scrolled = true;
        scroll = row.contentX;
        scrolled = false;
    }

    // The row then stops at the nearest tile.
    function settle() {
        keepScroll();
        first = Math.max(0, Math.min(Math.round(scroll / step), tiles - fit));
        scroll = restScroll;
        if (shell.touchActs)
            shell.touchScrolled(Shell.RecentRow, inSystemRow || focusIndex >= first && focusIndex < first + fit);
    }

    onRestScrollChanged: scroll = restScroll
    onFocusIndexChanged: followFocus()
    onFitChanged: followFocus()
    onTilesChanged: followFocus()
    Behavior on scroll {
        enabled: !Motion.reduced && !root.scrolled

        SpringAnimation {
            spring: Tokens.scrollSpring
            damping: Tokens.scrollDamping
        }
    }

    Connections {
        target: root.shell

        // A press shows the focus again; a scroll that ends stays there.
        function onFocusHiddenChanged() {
            if (!root.shell.touchActs)
                root.followFocus();
        }
    }

    Backdrop {
        id: backdrop

        anchors.fill: parent
        shell: root.shell
        theme: root.shell.themeIndex
    }

    Flickable {
        id: row

        y: root.rowTop
        width: parent.width
        height: root.tile
        contentX: root.scroll
        contentWidth: width + Math.max(0, root.tiles - root.fit) * root.step
        interactive: root.takesTouch && root.finger.scrolls(row)
        flickableDirection: Flickable.HorizontalFlick
        boundsBehavior: Flickable.StopAtBounds
        onInteractiveChanged: if (!interactive)
            cancelFlick()
        onMovementStarted: root.followFinger()
        onMovementEnded: root.settle()
        transform: Nudge {
            id: rowNudge

            metrics: root.metrics
        }

        Row {
            x: root.metrics.marginX
            spacing: root.metrics.homeTileGap

            Repeater {
                id: slots

                model: root.tiles

                delegate: Item {
                    id: slot

                    required property int index
                    readonly property alias tile: tile
                    readonly property bool focused: root.showsFocus && !root.inSystemRow && index === root.focusIndex
                    readonly property int game: index < root.shell.recentGames.length ? root.shell.recentGames[index] : -1
                    readonly property bool library: root.shell.libraryTile && index === root.tiles - 1

                    z: focused ? 1 : 0
                    width: root.tile
                    height: root.tile

                    Tap {
                        id: tap

                        metrics: root.metrics
                        enabled: root.takesTouch
                        onTapped: point => root.shell.touchTapped(point.id, Shell.RecentRow, slot.index)
                    }

                    // The title, over the focused tile and clear of its ring; a
                    // tile without art shows it inside.
                    UiText {
                        visible: !root.metrics.narrow
                        y: -height - root.metrics.space3 - (root.metrics.focusGap + root.metrics.focusRingWidth) * lift.level - slot.height * (lift.level - 1) / 2
                        width: parent.width
                        metrics: root.metrics
                        textStyle: UiText.Label
                        elide: Text.ElideRight
                        text: slot.library ? Strings.library : slot.game >= 0 && root.shell.titleCover(slot.game).toString() !== "" ? root.shell.titleName(slot.game) : ""
                        opacity: slot.focused ? 1 : 0

                        Behavior on opacity {
                            NumberAnimation {
                                duration: Tokens.durationFast
                            }
                        }
                    }

                    Item {
                        anchors.fill: parent
                        transform: Lift {
                            id: lift

                            target: slot
                            focused: slot.focused
                            touched: tap.pressed
                            focusScale: Tokens.tileFocusScale
                        }

                        GameTile {
                            id: tile

                            anchors.fill: parent
                            visible: slot.game >= 0 && slot.game !== root.away
                            radius: root.tileRadius
                            color: Tokens.bgTile
                            showsTitle: !root.metrics.narrow
                            metrics: root.metrics
                            name: slot.game >= 0 ? root.shell.titleName(slot.game) : ""
                            cover: slot.game >= 0 ? root.shell.titleCover(slot.game) : ""
                            paused: slot.game >= 0 && slot.game === root.shell.suspendedGame && slot.game !== root.shell.launchedGame && !root.metrics.narrow
                            spinner: !root.metrics.narrow && slot.game >= 0 && slot.game === root.shell.spinnerGame
                            focused: slot.focused
                            onLoadingChanged: root.loadingCovers += loading ? 1 : -1
                        }

                        LibraryTile {
                            anchors.fill: parent
                            visible: slot.library
                            radius: root.tileRadius
                            small: root.metrics.narrow
                            metrics: root.metrics
                            games: root.shell.libraryGames
                            apps: root.shell.libraryApps
                            focused: slot.focused
                        }

                        EmptySlot {
                            anchors.fill: parent
                            visible: slot.game < 0 && !slot.library
                            radius: root.tileRadius
                            metrics: root.metrics
                            focused: slot.focused
                        }
                    }
                }
            }
        }
    }

    Loader {
        id: title

        x: root.metrics.marginX
        y: root.metrics.homeTop
        width: parent.width - 2 * x
        active: root.metrics.narrow

        sourceComponent: FocusedTitle {
            shell: root.shell
            metrics: root.metrics
            away: root.away
            overPicture: root.overPicture
            game: root.focusIndex < root.shell.recentGames.length ? root.shell.recentGames[root.focusIndex] : -1
            library: root.shell.libraryTile && root.focusIndex === root.tiles - 1
        }
    }

    Rectangle {
        id: system

        readonly property real padding: root.metrics.narrow ? 0 : root.metrics.space3

        x: root.metrics.narrow ? root.metrics.marginX : (parent.width - width) / 2
        y: root.systemRowTop - padding
        width: buttons.width + 2 * padding
        height: buttons.height + 2 * padding
        radius: height / 2
        color: root.metrics.narrow ? "transparent" : Tokens.bgRaised
        transform: Nudge {
            id: systemNudge

            metrics: root.metrics
        }

        Row {
            id: buttons

            anchors.centerIn: parent
            spacing: root.metrics.homeButtonGap

            HomeButton {
                icon: "plus"
                //: A button of home: opens the page that brings games to the console.
                text: qsTr("Add")
                focused: root.showsFocus && root.shell.systemFocus === Shell.AddButton
                touched: addTap.pressed

                Tap {
                    id: addTap

                    metrics: root.metrics
                    enabled: root.takesTouch
                    onTapped: point => root.shell.touchTapped(point.id, Shell.HomeButtons, 1)
                }
            }

            HomeButton {
                icon: "gear-six"
                text: qsTr("Settings")
                focused: root.showsFocus && root.shell.systemFocus === Shell.SettingsButton
                touched: settingsTap.pressed

                Tap {
                    id: settingsTap

                    metrics: root.metrics
                    enabled: root.takesTouch
                    onTapped: point => root.shell.touchTapped(point.id, Shell.HomeButtons, 2)
                }
            }

            HomeButton {
                icon: "power"
                //: The button that opens the menu to sleep, restart or power off.
                text: qsTr("Power")
                held: root.shell.writing
                focused: root.showsFocus && root.shell.systemFocus === Shell.PowerButton
                touched: powerTap.pressed

                Tap {
                    id: powerTap

                    metrics: root.metrics
                    enabled: root.takesTouch
                    onTapped: point => root.shell.touchTapped(point.id, Shell.HomeButtons, 3)
                }
            }
        }
    }

    component HomeButton: SystemButton {
        width: root.metrics.homeButton
        metrics: root.metrics
        iconSize: root.metrics.homeButtonIcon
        labelled: !root.metrics.narrow
    }

    // The name of the focused button, where there is no room under it.
    UiText {
        visible: root.metrics.narrow
        anchors.left: system.right
        anchors.leftMargin: root.metrics.space4
        anchors.verticalCenter: system.verticalCenter
        metrics: root.metrics
        textStyle: UiText.Label
        text: Array.from(buttons.children).find(button => button.focused)?.text ?? ""
    }

    Connections {
        target: root.shell
        enabled: root.active

        function onBoundaryReached(direction) {
            (root.inSystemRow ? systemNudge : rowNudge).play(direction);
        }
    }
}
