pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The profiles in one row, oldest first, one of them marked. The tiles are
// sized so that eight fit in `available`; a longer row scrolls by whole
// tiles, and overflows on each side it can scroll to.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // The width the row may take.
    required property real available
    // A position in the row; -1 for none.
    required property int focusIndex
    // Whether the focused tile is drawn focused.
    required property bool showsFocus
    // The position of the profile that has the mark.
    required property int markedIndex
    // Whether the row ends with "Add a profile".
    property bool addTile: false
    // The position of the tile that shows the spinner; -1 for none.
    property int spinnerIndex: -1
    property color surface: Tokens.bgBase
    property bool takesTouch: false

    readonly property int tiles: shell.profiles.length + (addTile ? 1 : 0)
    readonly property real tileWidth: metrics.profileTileWidth(available)
    readonly property real step: tileWidth + metrics.profileTileGap
    readonly property int fit: metrics.profileColumns(available)
    readonly property bool overflows: tiles > fit
    // What a column leaves around its disc for the focus ring, at the size the
    // focused tile grows to.
    readonly property int ringRoom: Math.ceil(metrics.focusGap + metrics.focusRingWidth + tileWidth * (Tokens.tileFocusScale - 1) / 2)
    // The height with a name on two lines, whatever the names are.
    readonly property real fullHeight: tileWidth - 2 * ringRoom + metrics.space3 + 2 * metrics.labelLine
    property int first: 0
    property real scroll: first * step

    signal tapped(int index, int finger)

    function widthOf(columns) {
        return columns * step - metrics.profileTileGap;
    }

    // Scrolls as little as keeps the focused tile in the row.
    function followFocus() {
        if (focusIndex >= 0)
            first = Math.max(0, Math.min(Math.max(first, focusIndex - fit + 1), focusIndex, tiles - fit));
    }

    onFocusIndexChanged: followFocus()
    onFitChanged: followFocus()
    onTilesChanged: followFocus()

    implicitWidth: widthOf(Math.min(tiles, fit))
    implicitHeight: row.implicitHeight

    Behavior on scroll {
        enabled: !Motion.reduced

        SpringAnimation {
            spring: Tokens.scrollSpring
            damping: Tokens.scrollDamping
        }
    }

    Row {
        id: row

        x: -root.scroll
        spacing: root.metrics.profileTileGap

        Repeater {
            model: root.shell.profiles

            delegate: ProfileTile {
                id: tile

                required property int index
                required property var modelData

                width: root.tileWidth
                ringRoom: root.ringRoom
                metrics: root.metrics
                name: Strings.profileName(modelData)
                picture: root.shell.avatarSource(modelData.avatar)
                marked: index === root.markedIndex
                focused: root.showsFocus && index === root.focusIndex
                spinner: index === root.spinnerIndex
                surface: root.surface
                touched: tap.pressed

                Tap {
                    id: tap

                    metrics: root.metrics
                    enabled: root.takesTouch
                    onTapped: point => root.tapped(tile.index, point.id)
                }
            }
        }

        ProfileTile {
            visible: root.addTile
            width: root.tileWidth
            ringRoom: root.ringRoom
            metrics: root.metrics
            name: qsTr("Add a profile")
            icon: "plus"
            focused: root.showsFocus && root.focusIndex === root.tiles - 1
            surface: root.surface
        }
    }
}
