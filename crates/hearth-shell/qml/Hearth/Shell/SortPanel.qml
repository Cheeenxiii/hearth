pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// "Sort and filter": the order of the library and which of its games show,
// each section headed by its name and what is chosen in it.
PanelTemplate {
    id: root

    readonly property var focused: shell.sortRows[shell.sortFocus]
    // A header's own height, and the space under it.
    readonly property real sectionHeight: metrics.captionLine + metrics.space2

    // The sections apart; Reset is in none.
    function section(row) {
        switch (row) {
        case Shell.NeverPlayedOnly:
            return 1;
        case Shell.AllPlatforms:
        case Shell.OnePlatform:
            return 2;
        case Shell.ResetSort:
            return 3;
        default:
            return 0;
        }
    }

    function label(row) {
        switch (row.row) {
        case Shell.SortByLastPlayed:
            return qsTr("Last played");
        case Shell.SortByName:
            return qsTr("Name");
        case Shell.SortByPlayTime:
            return qsTr("Play time");
        case Shell.NeverPlayedOnly:
            return qsTr("Never played");
        case Shell.AllPlatforms:
            return qsTr("All");
        case Shell.OnePlatform:
            return Strings.platform(row.system);
        case Shell.ResetSort:
            return qsTr("Reset");
        default:
            return "";
        }
    }

    // Over the row at `index` when it is the first of its section.
    function sectionHeader(index) {
        const rows = shell.sortRows;
        const at = section(rows[index].row);
        if (at === 3 || (index > 0 && at === section(rows[index - 1].row)))
            return "";
        const name = [qsTr("Sort by"), qsTr("Filter"), qsTr("Original platform")][at];
        const chosen = rows.find(row => row.chosen && section(row.row) === at);
        return chosen ? qsTr("%1 · %2").arg(name).arg(label(chosen)) : name;
    }

    header: UiText {
        height: root.metrics.headingLine
        metrics: root.metrics
        textStyle: UiText.Heading
        text: qsTr("Sort and filter")
    }

    focusIndex: shell.sortFocus
    places: {
        let end = -metrics.space4;
        return shell.sortRows.map((row, index) => {
            const headed = sectionHeader(index) !== "";
            const stop = end + (headed || row.row === Shell.ResetSort ? metrics.space4 : 0);
            const top = stop + (headed ? sectionHeight : 0);
            end = top + metrics.rowHeight;
            return {
                top: top,
                stop: stop
            };
        });
    }
    footerHeight: metrics.space4 + metrics.captionLine
    hints: [
        {
            button: HintBar.Back,
            label: qsTr("Close")
        },
        {
            button: HintBar.Accept,
            label: focused?.row !== Shell.NeverPlayedOnly ? qsTr("Choose") : focused.chosen ? qsTr("Turn off") : qsTr("Turn on")
        }
    ]

    Repeater {
        model: root.shell.sortRows

        delegate: MenuRow {
            id: row

            required property int index
            required property var modelData

            y: root.places[index]?.top ?? 0
            width: root.rowsWidth
            metrics: root.metrics
            text: root.label(modelData)
            toggles: modelData.row === Shell.NeverPlayedOnly
            on: modelData.chosen
            checked: modelData.chosen && !toggles
            focused: index === root.shell.sortFocus && root.showsFocus

            UiText {
                x: root.metrics.rowPadding
                y: -root.sectionHeight
                metrics: root.metrics
                textStyle: UiText.Caption
                color: Tokens.textTertiary
                text: root.sectionHeader(row.index)
            }
        }
    }

    UiText {
        x: root.metrics.rowPadding
        y: (root.places[root.places.length - 1]?.top ?? 0) + root.metrics.rowHeight + root.metrics.space4
        metrics: root.metrics
        textStyle: UiText.Caption
        color: Tokens.textTertiary
        text: root.shell.libraryCount === 1 ? qsTr("1 game shown") : qsTr("%1 games shown").arg(root.shell.libraryCount)
    }
}
