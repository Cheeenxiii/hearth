pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What was added to a game since it was imported, under what can be done with its
// previous version, beside its art.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the page has the focus, and its edges answer.
    required property bool active
    readonly property int game: shell.optionsGame
    readonly property var hints: {
        const back = {
            button: HintBar.Back,
            label: qsTr("Back")
        };
        return shell.hasPrevious ? [back,
            {
                button: HintBar.Accept,
                label: qsTr("Choose")
            }
        ] : [back];
    }

    // What a line shows of an addition.
    function entry(index: int): var {
        const addition = shell.additions[index];
        const day = WallClock.day(addition.added, WallClock.today);
        return {
            text: addition.name,
            //: Of what was added to a game: %1 is its version, and %2 the day, such as "Today" or "18 July 2026".
            value: addition.version !== "" ? qsTr("%1 · %2").arg(addition.version).arg(day) : day
        };
    }

    transform: Nudge {
        id: nudge

        metrics: root.metrics
    }

    Column {
        id: top

        x: root.metrics.marginX
        y: root.metrics.contentTop
        width: root.width / 2 - x
        spacing: root.metrics.space4

        UiText {
            x: root.metrics.rowPadding
            width: parent.width - 2 * x
            // On one line, elided text takes the font's own height.
            height: root.metrics.titleLine
            metrics: root.metrics
            textStyle: UiText.Title
            elide: Text.ElideRight
            text: root.game >= 0 ? root.shell.titleName(root.game) : ""
        }

        Column {
            width: parent.width
            visible: root.shell.hasPrevious

            UiText {
                x: root.metrics.rowPadding
                metrics: root.metrics
                textStyle: UiText.Caption
                color: Tokens.textTertiary
                //: Over what can be done with the version that a game had before the last update or add-on.
                text: qsTr("Previous version")
            }

            MenuRow {
                width: parent.width
                metrics: root.metrics
                //: Under "Previous version": gives a game back the files of that version.
                text: qsTr("Go back to it")
                value: root.shell.previousVersion
                cycles: false
                focused: root.active && root.shell.previousFocus === 0
            }

            MenuRow {
                width: parent.width
                metrics: root.metrics
                //: Under "Previous version", which it deletes: it frees the size beside it.
                text: qsTr("Delete it")
                value: Strings.size(root.shell.previousBytes)
                cycles: false
                focused: root.active && root.shell.previousFocus === 1
            }
        }

        UiText {
            x: root.metrics.rowPadding
            metrics: root.metrics
            textStyle: UiText.Caption
            color: Tokens.textTertiary
            //: Over the list of the updates and add-ons of a game.
            text: qsTr("Added to the game")
        }
    }

    MenuRuler {
        id: ruler

        width: top.width
        metrics: root.metrics
        cycles: false
        count: root.shell.additions.length

        function entry(index: int): var {
            return root.entry(index);
        }
    }

    ListView {
        id: list

        // Whole rows only.
        readonly property int lines: Math.max(1, Math.floor((root.metrics.contentBottom - y) / ruler.implicitHeight))

        x: top.x
        y: top.y + top.height + root.metrics.space2
        width: top.width
        height: Math.min(count, lines) * ruler.implicitHeight
        clip: true
        interactive: false
        model: root.shell.additions.length
        contentY: root.shell.additionsFirstLine * ruler.implicitHeight
        onLinesChanged: root.shell.setAdditionLines(lines)
        Component.onCompleted: root.shell.setAdditionLines(lines)

        delegate: MenuRow {
            required property int index
            readonly property var entry: root.entry(index)

            width: list.width
            height: ruler.implicitHeight
            metrics: root.metrics
            text: entry.text
            value: entry.value
            cycles: false
        }
    }

    ScrollIndicator {
        anchors.left: list.right
        anchors.leftMargin: root.metrics.space4
        y: list.y
        height: list.height
        metrics: root.metrics
        total: list.count
        shown: list.lines
        from: root.shell.additionsFirstLine
    }

    GameArt {
        shell: root.shell
        metrics: root.metrics
        showsTitle: false
    }

    Connections {
        target: root.shell
        enabled: root.active

        function onBoundaryReached(direction) {
            nudge.play(direction);
        }
    }
}
