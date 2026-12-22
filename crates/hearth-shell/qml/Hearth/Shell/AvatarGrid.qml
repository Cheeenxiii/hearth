pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The pictures a player chooses from. When they do not all fit they scroll
// by whole rows, the focused one with a row of context on each side.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the focused picture is drawn focused.
    required property bool showsFocus
    // The picture that has the mark; empty for none.
    required property string current

    readonly property int columns: metrics.avatarColumns(width)
    readonly property real tile: metrics.avatarTileWidth(width)
    readonly property real step: tile + metrics.avatarGap
    readonly property real contentBottom: height - metrics.descriptionBottom
    readonly property int rows: Math.ceil(Avatars.names.length / columns)
    readonly property int shownRows: Math.floor((contentBottom - metrics.contentTop + metrics.avatarGap) / step)
    readonly property int focusedRow: Math.floor(shell.avatarFocus / columns)
    readonly property int lastFirst: Math.max(0, rows - shownRows)
    property int first: 0
    // In rows: while the window has no size yet, a step has none either, and
    // an animation would not leave that value.
    property real scroll: first

    function followFocus() {
        const target = Math.min(Math.max(first, focusedRow + 2 - shownRows), focusedRow - 1);
        first = Math.max(0, Math.min(target, lastFirst));
    }

    onFocusedRowChanged: followFocus()
    onLastFirstChanged: followFocus()
    onColumnsChanged: shell.setAvatarColumns(columns)
    Component.onCompleted: shell.setAvatarColumns(columns)

    Behavior on scroll {
        enabled: !root.shell.reducedMotion

        SpringAnimation {
            spring: Tokens.scrollSpring
            damping: Tokens.scrollDamping
            epsilon: 0.001
        }
    }

    Item {
        id: viewport

        y: root.metrics.contentTop - topFade.height
        width: parent.width
        height: root.contentBottom - y
        clip: true

        Grid {
            x: root.metrics.marginX
            y: topFade.height - root.scroll * root.step
            columns: root.columns
            spacing: root.metrics.avatarGap

            Repeater {
                model: Avatars.names

                delegate: Avatar {
                    required property int index
                    required property string modelData

                    width: root.tile
                    metrics: root.metrics
                    avatar: modelData
                    marked: modelData === root.current
                    focused: root.showsFocus && index === root.shell.avatarFocus
                }
            }
        }

        Fade {
            id: topFade

            height: root.metrics.space4
            opacity: Math.min(1, root.scroll * root.step / height)
        }

        Fade {
            anchors.bottom: parent.bottom
            height: root.metrics.hintFade
            rotation: 180
            opacity: Math.min(1, (root.lastFirst - root.scroll) * root.step / height)
        }
    }

    ScrollIndicator {
        x: parent.width - root.metrics.marginX + root.metrics.space4
        y: root.metrics.contentTop
        height: root.contentBottom - y
        metrics: root.metrics
        total: root.rows
        shown: root.shownRows
        from: root.scroll
    }

    // From the background, at its top, to what scrolls under it.
    component Fade: Rectangle {
        width: viewport.width
        gradient: Gradient {
            GradientStop {
                position: 0
                color: Tokens.bgBase
            }
            GradientStop {
                position: 1
                color: Qt.alpha(Tokens.bgBase, 0)
            }
        }
    }
}
