pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// One game or app on a narrow screen, in place of its options and its
// details: its cover, what the console knows of it, and what can be done with
// it on one line.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the page has the focus, and its edges answer.
    required property bool active
    readonly property var title: shell.optionTitle
    readonly property list<int> entries: shell.optionEntries
    // Whether the console can run it.
    readonly property bool plays: entries[0] === Shell.PlayOption
    readonly property var hints: {
        const back = {
            button: HintBar.Back,
            label: qsTr("Back")
        };
        const entry = entries[shell.optionFocus];
        return entry === undefined ? [back] : [back,
            {
                button: HintBar.Accept,
                label: entry === Shell.PlayOption ? actions.label(entry) : actions.hint(entry)
            }
        ];
    }

    GameActions {
        id: actions

        shell: root.shell
    }

    GameTile {
        id: cover

        x: root.metrics.marginX
        y: root.metrics.itemTop
        width: root.metrics.itemCover
        height: width
        metrics: root.metrics
        name: actions.game >= 0 ? root.shell.titleName(actions.game) : ""
        cover: actions.game >= 0 ? root.shell.titleCover(actions.game) : ""
        showsTitle: false
        paused: actions.game >= 0 && actions.game === root.shell.suspendedGame
        spinner: actions.game >= 0 && actions.game === root.shell.spinnerGame
    }

    TitleWords {
        anchors.left: cover.right
        anchors.leftMargin: root.metrics.space5
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        anchors.verticalCenter: cover.verticalCenter
        metrics: root.metrics
        room: cover.height + 2 * root.metrics.space4
        name: cover.name
        facts: {
            if (actions.game < 0)
                return [];
            const origin = [Strings.platform(root.title.system), Strings.size(root.title.size)].filter(fact => fact !== "").join(" · ");
            const state = actions.beyond ? [Strings.beyond] : root.title.slow === true ? [Strings.slow] : [];
            return [origin, ...state, ...Strings.playedLines(actions.app, root.title.playSeconds, root.title.lastPlayed),
                //: %1 is the day a game or an app was added to the console, such as "Today" or "18 July 2026".
                qsTr("Added: %1").arg(WallClock.day(root.title.added, WallClock.today))].filter(fact => fact !== "");
        }
    }

    ActionRow {
        x: root.metrics.marginX
        y: cover.y + cover.height + root.metrics.space5
        metrics: root.metrics
        action: root.plays ? actions.label(Shell.PlayOption) : ""
        icon: actions.icon(Shell.PlayOption)
        others: root.entries.filter(entry => entry !== Shell.PlayOption).map(entry => ({
                    icon: entry === Shell.FavouriteOption && actions.favourite ? "check" : actions.icon(entry),
                    text: actions.shortLabel(entry)
                }))
        focusIndex: root.active ? root.shell.optionFocus + (root.plays ? 0 : 1) : -1
        transform: Nudge {
            id: nudge

            metrics: root.metrics
        }
    }

    Connections {
        target: root.shell
        enabled: root.active

        function onBoundaryReached(direction) {
            nudge.play(direction);
        }
    }
}
