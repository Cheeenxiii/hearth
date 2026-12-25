pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Home on a narrow screen: what the recent row has in focus, its cover large and
// its name beside it.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // A game or an app; -1 for the Library tile or an empty slot.
    required property int game
    required property bool library

    height: metrics.homeTile

    component Words: TitleWords {
        anchors.verticalCenter: parent.verticalCenter
        x: root.metrics.homeTile + root.metrics.space5
        width: root.width - x
        metrics: root.metrics
        room: root.height
    }

    Repeater {
        model: root.shell

        delegate: Loader {
            id: entry

            required property int game
            required property string name
            required property bool app
            required property url cover
            required property real playSeconds
            required property var lastPlayed

            anchors.fill: parent
            active: game === root.game

            sourceComponent: Item {
                GameTile {
                    width: root.metrics.homeTile
                    height: width
                    metrics: root.metrics
                    name: entry.name
                    cover: entry.cover
                    showsTitle: false
                    paused: entry.game === root.shell.suspendedGame && entry.game !== root.shell.launchedGame
                    spinner: entry.game === root.shell.spinnerGame
                }

                Words {
                    name: entry.name
                    facts: Strings.playedLines(entry.app, entry.playSeconds, entry.lastPlayed)
                }
            }
        }
    }

    Loader {
        anchors.fill: parent
        active: root.library

        sourceComponent: Item {
            LibraryTile {
                width: root.metrics.homeTile
                height: width
                metrics: root.metrics
                small: true
            }

            Words {
                name: Strings.library
                facts: [Strings.titleCount(root.shell.libraryGames, root.shell.libraryApps)]
            }
        }
    }
}
