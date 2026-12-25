pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What the console knows of one game or app, and its removal, beside its art.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the page has the focus, and its edges answer.
    required property bool active
    readonly property int game: shell.optionsGame
    readonly property string gameName: game >= 0 ? shell.titleName(game) : ""
    readonly property var title: shell.optionTitle
    readonly property bool app: shell.titleIsApp(game)
    readonly property bool played: title.lastPlayed !== undefined
    // The height that the rows, and what is under the name, leave to it.
    readonly property real nameRoom: metrics.contentBottom - metrics.contentTop - metrics.space3 - rows.height - (manage.visible ? manage.height + metrics.space3 : 0) - (slow.visible ? slow.height + metrics.space1 : 0)
    readonly property int nameLines: Math.max(1, Math.min(3, Math.floor(nameRoom / metrics.titleLine)))
    readonly property var hints: {
        const back = {
            button: HintBar.Back,
            label: qsTr("Back")
        };
        return shell.detailsRows.length > 0 ? [back,
            {
                button: HintBar.Accept,
                label: qsTr("Choose")
            }
        ] : [back];
    }

    transform: Nudge {
        id: nudge

        metrics: root.metrics
    }

    Column {
        x: root.metrics.marginX
        y: root.metrics.contentTop
        width: root.width / 2 - x
        spacing: root.metrics.space3

        Column {
            x: root.metrics.rowPadding
            width: parent.width - 2 * x
            spacing: root.metrics.space1

            UiText {
                width: parent.width
                metrics: root.metrics
                textStyle: UiText.Title
                wrapMode: Text.Wrap
                maximumLineCount: root.nameLines
                elide: Text.ElideRight
                text: root.gameName
            }

            UiText {
                id: slow

                width: parent.width
                visible: root.title.slow === true
                metrics: root.metrics
                color: Tokens.textSecondary
                wrapMode: Text.Wrap
                text: qsTr("Runs slower than it should on this console")
            }
        }

        Column {
            id: rows

            width: parent.width

            Repeater {
                model: root.game < 0 ? [] : [
                    // Only Windows games have a version.
                    root.shell.gameVersion !== "" ? {
                        //: Above the version of a game, as its makers write it.
                        label: qsTr("Version"),
                        value: root.shell.gameVersion
                    } : {
                        label: qsTr("Original platform"),
                        value: Strings.platform(root.title.system)
                    },
                    {
                        label: qsTr("Play time"),
                        value: root.app ? "" : root.played ? Strings.duration(root.title.playSeconds) : qsTr("Never played")
                    },
                    {
                        label: root.app ? qsTr("Last opened") : qsTr("Last played"),
                        //: %1 is a day, such as "Today" or "18 July 2026", and %2 a time, such as "20:15".
                        value: root.played ? qsTr("%1, %2").arg(WallClock.day(root.title.lastPlayed, WallClock.today)).arg(WallClock.timeOf(root.title.lastPlayed)) : ""
                    },
                    {
                        //: Above the day a game or an app was added to the console.
                        label: qsTr("Added"),
                        value: WallClock.day(root.title.added, WallClock.today)
                    },
                    {
                        //: Above the space a game or an app takes on the console.
                        label: qsTr("Size"),
                        value: Strings.size(root.title.size)
                    }
                ].filter(row => row.value !== "")

                delegate: MenuRow {
                    required property var modelData

                    width: rows.width
                    height: textHeight + 2 * root.metrics.space2
                    metrics: root.metrics
                    text: modelData.label
                    value: modelData.value
                }
            }
        }

        Column {
            id: manage

            visible: root.shell.detailsRows.length > 0
            width: parent.width

            Repeater {
                model: root.shell.detailsRows

                delegate: MenuRow {
                    required property int index
                    required property int modelData
                    readonly property bool opensAdditions: modelData === Shell.AdditionsRow

                    width: manage.width
                    metrics: root.metrics
                    text: {
                        if (opensAdditions)
                            //: Opens the list of the updates and add-ons that a game got since it was imported.
                            return qsTr("Updates");
                        return root.app ? qsTr("Remove app") : qsTr("Remove game");
                    }
                    icon: opensAdditions ? "plus" : "trash"
                    opensPage: opensAdditions
                    focused: root.active && index === root.shell.detailsFocus
                }
            }
        }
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
