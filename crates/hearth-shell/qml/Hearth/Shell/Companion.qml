pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The window of an output beside the primary one: the game focused on home,
// or the time and date when home has none; while a game plays, the time and
// that game's title. It takes no input, and changes with a cross-fade.
Rectangle {
    id: root

    required property ShellController shell
    readonly property bool playing: shell.screen === Shell.Playing || (shell.screen === Shell.HomeMenu && shell.menuOverGame)
    // An index, or -1.
    readonly property int focusedGame: {
        if (playing || shell.firstBootOpen || shell.installerOpen || shell.settingsOpen || shell.importOpen || shell.systemFocus !== Shell.NoButton)
            return -1;
        if (shell.libraryOpen)
            return shell.gameAtRow(shell.libraryFocus);
        return shell.recentFocus < shell.recentGames.length ? shell.recentGames[shell.recentFocus] : -1;
    }

    color: Tokens.bgBase

    component CrossFade: Behavior {
        NumberAnimation {
            duration: Tokens.durationSlow
            easing.type: Tokens.easingMove
        }
    }

    // The time over what goes with it, moved every minute to spare the
    // panel.
    component ClockBlock: Column {
        id: block

        required property color clockColor
        // In parts of `burnInShift`.
        property point shift: Qt.point(0, 0)

        anchors.left: parent.left
        anchors.leftMargin: metrics.marginX + shift.x * metrics.burnInShift
        anchors.verticalCenter: parent.verticalCenter
        anchors.verticalCenterOffset: shift.y * metrics.burnInShift
        visible: opacity > 0

        CrossFade on opacity {}

        Connections {
            target: WallClock

            function onChanged() {
                block.shift = Qt.point(Math.random(), 2 * Math.random() - 1);
            }
        }

        Clock {
            metrics: metrics
            font.pixelSize: metrics.companionClockSize
            lineHeightMode: Text.ProportionalHeight
            lineHeight: 1
            color: block.clockColor
        }
    }

    Metrics {
        id: metrics

        viewHeight: root.height
        uiScale: root.shell.uiScale
    }

    Wordmark {
        anchors.centerIn: parent
        metrics: metrics
        opacity: root.shell.firstBootOpen || root.shell.installerOpen ? 1 : 0
        visible: opacity > 0

        CrossFade on opacity {}
    }

    ClockBlock {
        clockColor: Tokens.textPrimary
        opacity: !root.playing && !root.shell.firstBootOpen && !root.shell.installerOpen && root.focusedGame < 0 ? 1 : 0

        UiText {
            metrics: metrics
            textStyle: UiText.Heading
            color: Tokens.textSecondary
            font.features: {
                "pnum": 1
            }
            text: WallClock.date
        }
    }

    ClockBlock {
        clockColor: Tokens.textTertiary
        opacity: root.playing ? 1 : 0

        UiText {
            // Kept while the block fades out after the game has ended.
            property string title

            Binding on title {
                when: root.playing && root.shell.sessionGame >= 0
                value: root.shell.titleName(root.shell.sessionGame)
                restoreMode: Binding.RestoreNone
            }

            width: root.width - 2 * metrics.marginX - metrics.burnInShift
            metrics: metrics
            textStyle: UiText.Heading
            color: Tokens.textTertiary
            elide: Text.ElideRight
            //: %1 is the title of a game.
            text: qsTr("Now playing: %1").arg(title)
        }

        // In text: Kenney Input Prompts has a HOME glyph for single brands only.
        UiText {
            metrics: metrics
            textStyle: UiText.Label
            color: Tokens.textTertiary
            //: HOME is the name printed on the button; it stays in capitals.
            text: qsTr("HOME opens the menu")
        }
    }

    Repeater {
        model: root.shell

        delegate: Loader {
            id: entry

            required property int game
            required property string name
            required property int hue
            required property url cover
            required property real playSeconds
            // Milliseconds since the Unix epoch, undefined for a game never
            // played.
            required property var lastPlayed

            anchors.fill: parent
            opacity: game === root.focusedGame ? 1 : 0
            active: opacity > 0

            CrossFade on opacity {}

            sourceComponent: Item {
                GameTile {
                    id: art

                    x: metrics.marginX
                    anchors.verticalCenter: parent.verticalCenter
                    width: metrics.companionArt
                    height: metrics.companionArt
                    metrics: metrics
                    name: entry.name
                    hue: entry.hue
                    cover: entry.cover
                    showsTitle: false
                    paused: entry.game === root.shell.suspendedGame
                }

                Column {
                    anchors.left: art.right
                    anchors.leftMargin: metrics.space7
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(metrics.stageTextWidth, parent.width - x - metrics.marginX)
                    spacing: metrics.space4

                    UiText {
                        width: parent.width
                        metrics: metrics
                        textStyle: UiText.Display
                        wrapMode: Text.Wrap
                        maximumLineCount: 3
                        elide: Text.ElideRight
                        text: entry.name
                    }

                    Column {
                        width: parent.width

                        Repeater {
                            model: entry.lastPlayed === undefined ? [
                                {
                                    label: qsTr("Never played"),
                                    value: ""
                                }
                            ] : [
                                {
                                    label: qsTr("Play time"),
                                    value: Strings.duration(entry.playSeconds)
                                },
                                {
                                    label: qsTr("Last played"),
                                    value: WallClock.day(entry.lastPlayed, WallClock.today)
                                }
                            ]

                            delegate: Item {
                                id: row

                                required property var modelData

                                width: parent.width
                                height: metrics.rowHeight

                                UiText {
                                    anchors.verticalCenter: parent.verticalCenter
                                    metrics: metrics
                                    text: row.modelData.label
                                }

                                UiText {
                                    anchors.right: parent.right
                                    anchors.verticalCenter: parent.verticalCenter
                                    metrics: metrics
                                    color: Tokens.textSecondary
                                    font.features: {
                                        "pnum": 1
                                    }
                                    text: row.modelData.value
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    ShutdownScene {
        shell: root.shell
    }
}
