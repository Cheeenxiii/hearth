pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What an output beside the primary one shows: the game or app focused on home,
// or the time and date when home has none; while a game plays, the time and
// that game's title. It takes no input, and changes with a cross-fade.
WindowContent {
    id: root

    readonly property bool playing: shell.screen === Shell.Playing || (shell.screen === Shell.QuickAccess && shell.menuOverGame)
    // An index, or -1.
    readonly property int focusedGame: {
        if (playing || shell.firstBootOpen || shell.installerOpen || shell.settingsOpen || shell.addOpen || shell.importOpen || shell.profilesOpen || shell.systemFocus !== Shell.NoButton)
            return -1;
        if (shell.libraryOpen)
            return shell.libraryGame;
        return shell.recentFocus < shell.recentGames.length ? shell.recentGames[shell.recentFocus] : -1;
    }

    // Tiles whose cover is loading.
    property int loadingCovers: 0

    ready: loadingCovers === 0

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

        viewWidth: root.width
        viewHeight: root.height
        panelHeight: root.panelHeight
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
            property bool app: false

            Binding on title {
                when: root.playing && root.shell.sessionGame >= 0
                value: root.shell.titleName(root.shell.sessionGame)
                restoreMode: Binding.RestoreNone
            }

            Binding on app {
                when: root.playing && root.shell.sessionGame >= 0
                value: root.shell.titleIsApp(root.shell.sessionGame)
                restoreMode: Binding.RestoreNone
            }

            width: root.width - 2 * metrics.marginX - metrics.burnInShift
            metrics: metrics
            textStyle: UiText.Heading
            color: Tokens.textTertiary
            elide: Text.ElideRight
            //: %1 is the title of a game.
            text: app ? title : qsTr("Now playing: %1").arg(title)
        }

        // In text: Kenney Input Prompts has a HOME glyph for single brands only.
        UiText {
            metrics: metrics
            textStyle: UiText.Label
            color: Tokens.textTertiary
            //: HOME is the name printed on the button; it stays in capitals.
            text: qsTr("Hold HOME for the menu")
        }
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
                    cover: entry.cover
                    coverSize: 2 * width
                    showsTitle: false
                    paused: entry.game === root.shell.suspendedGame
                    onLoadingChanged: root.loadingCovers += loading ? 1 : -1
                    Component.onDestruction: root.loadingCovers -= loading ? 1 : 0
                }

                TitleWords {
                    visible: metrics.narrow
                    anchors.left: art.right
                    anchors.leftMargin: metrics.space5
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - x - metrics.marginX
                    metrics: metrics
                    nameLines: linesIn(art.height)
                    name: entry.name
                    facts: Strings.playedLines(entry.app, entry.playSeconds, entry.lastPlayed)
                }

                Column {
                    visible: !metrics.narrow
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
                            model: {
                                if (entry.lastPlayed === undefined)
                                    return [
                                        {
                                            label: entry.app ? qsTr("Never opened") : qsTr("Never played"),
                                            value: ""
                                        }
                                    ];
                                const last = {
                                    label: entry.app ? qsTr("Last opened") : qsTr("Last played"),
                                    value: WallClock.day(entry.lastPlayed, WallClock.today)
                                };
                                return entry.app ? [last] : [
                                    {
                                        label: qsTr("Play time"),
                                        value: Strings.duration(entry.playSeconds)
                                    },
                                    last
                                ];
                            }

                            // Its text is level with the title.
                            delegate: MenuRow {
                                required property var modelData

                                x: -metrics.rowPadding
                                width: parent.width + 2 * metrics.rowPadding
                                metrics: metrics
                                text: modelData.label
                                value: modelData.value
                                cycles: false
                            }
                        }
                    }
                }
            }
        }
    }
}
