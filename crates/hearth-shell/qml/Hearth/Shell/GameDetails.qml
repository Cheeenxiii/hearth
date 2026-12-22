pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What the console knows of one game, beside its art. Nothing here takes
// focus.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the page has the focus, and its edges answer.
    required property bool active
    readonly property int game: shell.optionsGame
    readonly property string gameName: game >= 0 ? shell.titleName(game) : ""
    readonly property var title: shell.optionTitle
    readonly property bool played: title.lastPlayed !== undefined

    transform: Nudge {
        id: nudge

        metrics: root.metrics
    }

    Column {
        x: root.metrics.marginX
        y: root.metrics.contentTop
        width: root.width / 2 - x
        spacing: root.metrics.space4

        UiText {
            x: root.metrics.rowPadding
            width: parent.width - 2 * x
            metrics: root.metrics
            textStyle: UiText.Title
            wrapMode: Text.Wrap
            maximumLineCount: 3
            elide: Text.ElideRight
            text: root.gameName
        }

        Column {
            id: rows

            width: parent.width

            Repeater {
                model: root.game < 0 ? [] : [
                    {
                        label: qsTr("Original platform"),
                        value: Strings.platform(root.title.system)
                    },
                    {
                        label: qsTr("Play time"),
                        value: root.played ? Strings.duration(root.title.playSeconds) : qsTr("Never played")
                    },
                    {
                        label: qsTr("Last played"),
                        //: %1 is a day, such as "Today" or "18 July 2026", and %2 a time, such as "20:15".
                        value: root.played ? qsTr("%1, %2").arg(WallClock.day(root.title.lastPlayed, WallClock.today)).arg(WallClock.timeOf(root.title.lastPlayed)) : ""
                    },
                    {
                        //: Above the day a game was added to the console.
                        label: qsTr("Added"),
                        value: WallClock.day(root.title.added, WallClock.today)
                    },
                    {
                        //: Above the space a game takes on the console.
                        label: qsTr("Size"),
                        value: Strings.size(root.title.size)
                    }
                ].filter(row => row.value !== "")

                delegate: MenuRow {
                    required property var modelData

                    width: rows.width
                    metrics: root.metrics
                    text: modelData.label
                    value: modelData.value
                }
            }
        }
    }

    // The whole art against the right margin, as large as the room beside the
    // rows allows.
    GameTile {
        readonly property real roomWidth: root.width / 2 - root.metrics.space5 - root.metrics.marginX
        readonly property real roomHeight: root.height - root.metrics.descriptionBottom - root.metrics.contentTop

        x: root.width - root.metrics.marginX - width
        y: root.metrics.contentTop
        width: Math.min(roomWidth, roomHeight * coverRatio)
        height: width / coverRatio
        metrics: root.metrics
        name: root.gameName
        hue: root.game >= 0 ? root.shell.titleHue(root.game) : 0
        cover: root.game >= 0 ? root.shell.titleCover(root.game) : ""
        coverSize: Math.max(roomWidth, roomHeight)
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
