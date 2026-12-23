pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Home's recent view, laid out from the bottom: the system row, the recent
// row (the suspended game first, then the other games, then empty slots or
// the Library tile) and, above it, the title of the focused tile.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the focused tile or button is drawn focused.
    required property bool showsFocus
    // Whether the view has the focus, and its edges answer.
    property bool active: false

    // Whether a button has the focus, of the system row or the profile button,
    // rather than the recent row.
    readonly property bool inSystemRow: shell.systemFocus !== Shell.NoButton
    readonly property int tiles: shell.recentSlots
    readonly property int focusIndex: shell.recentFocus
    readonly property int focusedGame: !inSystemRow && focusIndex < shell.recentGames.length ? shell.recentGames[focusIndex] : -1
    readonly property bool libraryFocused: !inSystemRow && shell.libraryTile && focusIndex === tiles - 1
    readonly property real systemRowTop: height - metrics.systemRowBottom - metrics.systemButton
    readonly property real rowTop: systemRowTop - metrics.homeRowGap - metrics.homeTile
    readonly property real step: metrics.homeTile + metrics.homeTileGap
    // Whether every cover is loaded, or cannot be.
    readonly property bool ready: loadingCovers === 0
    // Tiles that fit whole between the margins.
    readonly property int fit: Math.max(1, Math.floor((width - 2 * metrics.marginX + metrics.homeTileGap) / step))
    // The tile at `marginX`. The row scrolls by whole tiles, so a tile
    // always starts at `marginX`; the margin, wider than the gap, shows the
    // edge of the tile beyond on each side the row can scroll to.
    property int first: 0
    property real scroll: first * step
    property int loadingCovers: 0
    // What stays behind fades while a game takes the screen.
    readonly property real restOpacity: shell.launchedGame >= 0 ? Tokens.launchDimLevel : 1

    // Scrolls as little as keeps the focused tile between the margins.
    function followFocus() {
        let target = first;
        if (focusIndex < target)
            target = focusIndex;
        else if (focusIndex >= target + fit)
            target = focusIndex - fit + 1;
        first = Math.max(0, Math.min(target, tiles - fit));
    }

    onFocusIndexChanged: followFocus()
    onFitChanged: followFocus()
    onTilesChanged: followFocus()
    Behavior on scroll {
        enabled: !Motion.reduced

        SpringAnimation {
            spring: Tokens.scrollSpring
            damping: Tokens.scrollDamping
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
                readonly property bool focused: root.showsFocus && !root.inSystemRow && index === root.focusIndex
                readonly property int game: index < root.shell.recentGames.length ? root.shell.recentGames[index] : -1
                readonly property bool library: root.shell.libraryTile && index === root.tiles - 1
                readonly property bool launched: game >= 0 && game === root.shell.launchedGame

                z: focused || launched ? 1 : 0
                opacity: launched ? 1 : root.restOpacity
                width: root.metrics.homeTile
                height: root.metrics.homeTile

                Behavior on opacity {
                    NumberAnimation {
                        duration: Tokens.durationSlow
                        easing.type: Tokens.easingMove
                    }
                }

                // The title, over the focused tile and clear of its ring; a
                // tile without art shows it inside.
                UiText {
                    y: -height - root.metrics.space3 - (root.metrics.focusGap + root.metrics.focusRingWidth) * lift.level - slot.height * (lift.level - 1) / 2
                    width: parent.width
                    metrics: root.metrics
                    textStyle: UiText.Label
                    elide: Text.ElideRight
                    text: slot.library ? qsTr("Library") : slot.game >= 0 && root.shell.titleCover(slot.game).toString() !== "" ? root.shell.titleName(slot.game) : ""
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
                        launched: slot.launched
                        focusScale: Tokens.tileFocusScale
                    }

                    GameTile {
                        anchors.fill: parent
                        visible: slot.game >= 0
                        metrics: root.metrics
                        name: slot.game >= 0 ? root.shell.titleName(slot.game) : ""
                        hue: slot.game >= 0 ? root.shell.titleHue(slot.game) : 0
                        cover: slot.game >= 0 ? root.shell.titleCover(slot.game) : ""
                        paused: slot.game >= 0 && slot.game === root.shell.suspendedGame && !slot.launched
                        spinner: slot.game >= 0 && slot.game === root.shell.spinnerGame
                        focused: slot.focused
                        onLoadingChanged: root.loadingCovers += loading ? 1 : -1
                    }

                    LibraryTile {
                        anchors.fill: parent
                        visible: slot.library
                        metrics: root.metrics
                        count: root.shell.libraryGames
                        focused: slot.focused
                    }

                    EmptySlot {
                        anchors.fill: parent
                        visible: slot.game < 0 && !slot.library
                        metrics: root.metrics
                        focused: slot.focused
                    }
                }
            }
        }
    }

    Rectangle {
        anchors.horizontalCenter: parent.horizontalCenter
        y: root.systemRowTop - root.metrics.space3
        width: buttons.width + 2 * root.metrics.space3
        height: buttons.height + 2 * root.metrics.space3
        radius: height / 2
        color: Tokens.bgRaised
        opacity: root.restOpacity
        transform: Nudge {
            id: systemNudge

            metrics: root.metrics
        }

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }

        Row {
            id: buttons

            anchors.centerIn: parent
            spacing: root.metrics.systemButtonGap

            SystemButton {
                metrics: root.metrics
                icon: "download-simple"
                //: A button of home: opens the import of games from a USB drive.
                text: qsTr("Import")
                focused: root.showsFocus && root.shell.systemFocus === Shell.ImportButton
            }

            SystemButton {
                metrics: root.metrics
                icon: "gear-six"
                text: qsTr("Settings")
                focused: root.showsFocus && root.shell.systemFocus === Shell.SettingsButton
            }

            SystemButton {
                metrics: root.metrics
                icon: "power"
                //: The button that opens the menu to sleep, restart or power off.
                text: qsTr("Power")
                held: root.shell.writing
                focused: root.showsFocus && root.shell.systemFocus === Shell.PowerButton
            }
        }
    }

    Connections {
        target: root.shell
        enabled: root.active

        function onBoundaryReached(direction) {
            (root.inSystemRow ? systemNudge : rowNudge).play(direction);
        }
    }
}
