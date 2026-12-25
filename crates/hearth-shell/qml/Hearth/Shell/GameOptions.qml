import QtQuick
import Hearth.Design
import Hearth.Shell

// What can be done with one game or app, in a panel from the left over home.
OptionsPanel {
    id: root

    readonly property GameActions actions: GameActions {
        shell: root.shell
    }

    entries: shell.optionEntries
    focusIndex: shell.optionFocus
    pages: [Shell.DetailsOption, Shell.ButtonsOption]
    apart: [Shell.CloseOption, Shell.RemoveOption]
    toggle: Shell.FavouriteOption
    on: actions.favourite
    acceptLabel: actions.hint(entries[focusIndex])
    icon: entry => actions.icon(entry)
    label: entry => actions.label(entry)

    header: PanelGameHeader {
        width: parent.width
        shell: root.shell
        metrics: root.metrics
        game: root.actions.game
        captions: {
            if (root.actions.beyond)
                return [Strings.beyond];
            return Strings.playedLines(root.actions.app, root.actions.title.playSeconds, root.actions.title.lastPlayed);
        }
    }
}
