pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What can be done with one game, in a panel from the left over home.
PanelTemplate {
    id: root

    readonly property int game: shell.optionsGame
    readonly property var title: shell.optionTitle

    function icon(entry) {
        switch (entry) {
        case Shell.DetailsOption:
            return "info";
        case Shell.CloseOption:
            return "x";
        case Shell.RemoveOption:
            return "trash";
        default:
            return "play";
        }
    }

    function label(entry) {
        switch (entry) {
        case Shell.DetailsOption:
            return qsTr("Game details");
        case Shell.CloseOption:
            return qsTr("Close game");
        case Shell.RemoveOption:
            return qsTr("Remove game");
        default:
            return game === shell.suspendedGame ? qsTr("Resume") : qsTr("Play");
        }
    }

    header: PanelGameHeader {
        readonly property bool played: root.title.lastPlayed !== undefined

        width: parent.width
        shell: root.shell
        metrics: root.metrics
        game: root.game
        captions: [Strings.played(root.title.playSeconds, played)].concat(played ? [qsTr("Last played: %1").arg(WallClock.day(root.title.lastPlayed, WallClock.today))] : [])
    }

    focusIndex: shell.optionFocus
    // Closing the game or removing it stands apart.
    places: shell.optionEntries.map((entry, i) => {
        const y = i * metrics.rowHeight + ([Shell.CloseOption, Shell.RemoveOption].includes(entry) ? metrics.space4 : 0);
        return {
            top: y,
            stop: y
        };
    })
    hints: [
        {
            button: HintBar.Back,
            label: qsTr("Close")
        },
        {
            button: HintBar.Accept,
            label: qsTr("Choose")
        }
    ]

    Repeater {
        model: root.shell.optionEntries

        delegate: MenuRow {
            required property int index
            required property int modelData

            y: root.places[index]?.top ?? 0
            width: root.rowsWidth
            metrics: root.metrics
            text: root.label(modelData)
            icon: root.icon(modelData)
            opensPage: modelData === Shell.DetailsOption
            focused: index === root.shell.optionFocus && root.showsFocus
        }
    }
}
