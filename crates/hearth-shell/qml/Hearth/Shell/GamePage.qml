pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// One game or app: its cover, what the console knows of it, and what can be done
// with it.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the page has the focus, and its edges answer.
    required property bool active
    // The game whose cover is away from its place; -1 for none.
    required property int away
    readonly property var title: shell.optionTitle
    readonly property list<int> entries: shell.optionEntries
    readonly property alias tile: item.tile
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

    ItemPage {
        id: item

        anchors.fill: parent
        metrics: root.metrics
        name: actions.game >= 0 ? root.shell.titleName(actions.game) : ""
        cover: actions.game >= 0 ? root.shell.titleCover(actions.game) : ""
        paused: actions.game >= 0 && actions.game === root.shell.suspendedGame
        away: actions.game >= 0 && actions.game === root.away
        spinner: actions.game >= 0 && actions.game === root.shell.spinnerGame
        facts: {
            if (actions.game < 0)
                return [];
            const origin = [Strings.platform(root.title.system), Strings.size(root.title.size)].filter(fact => fact !== "").join(" · ");
            const state = actions.beyond ? [Strings.beyond] : root.title.slow === true ? [Strings.slow] : [];
            const played = Strings.playedLines(actions.app, root.title.playSeconds, root.title.lastPlayed);
            if (root.metrics.itemBeside)
                return [played.join(" · "), origin, ...state].filter(fact => fact !== "");
            return [origin, ...state, ...played,
                //: %1 is the day a game or an app was added to the console, such as "Today" or "18 July 2026".
                qsTr("Added: %1").arg(WallClock.day(root.title.added, WallClock.today))].filter(fact => fact !== "");
        }
        action: root.plays ? actions.label(Shell.PlayOption) : ""
        icon: actions.icon(Shell.PlayOption)
        others: root.entries.filter(entry => entry !== Shell.PlayOption).map(entry => ({
                    icon: entry === Shell.FavouriteOption && actions.favourite ? "check" : actions.icon(entry),
                    text: actions.label(entry)
                }))
        focusIndex: root.active ? root.shell.optionFocus + (root.plays ? 0 : 1) : -1
    }

    Connections {
        target: root.shell
        enabled: root.active

        function onBoundaryReached(direction) {
            item.nudge(direction);
        }
    }
}
