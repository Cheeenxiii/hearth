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
    // The game whose cover is away from its tile; -1 for none.
    required property int away
    required property bool library
    // Whether a picture is behind it, over which only the brightest text is read.
    required property bool overPicture

    height: metrics.homeTile

    // The cover of `game`, or null when it is not the one in focus.
    function tileOf(game: int): Item {
        return Array.from(entries.children).find(entry => entry.game === game)?.item?.tile ?? null;
    }

    component Words: TitleWords {
        anchors.verticalCenter: parent.verticalCenter
        x: root.metrics.homeTile + root.metrics.space5
        width: root.width - x
        metrics: root.metrics
        nameLines: linesIn(root.height)
        factsColor: root.overPicture ? Tokens.textPrimary : Tokens.textSecondary
    }

    Item {
        id: entries

        anchors.fill: parent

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
                    readonly property alias tile: tile

                    GameTile {
                        id: tile

                        visible: entry.game !== root.away
                        width: root.metrics.homeTile
                        height: width
                        metrics: root.metrics
                        color: Tokens.bgTile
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
