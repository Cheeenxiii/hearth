pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The order of the library and what it leaves out, in a panel from the left
// over it.
SidePanel {
    id: root

    readonly property list<var> values: shell.sortingRows
    readonly property var focusedRow: values[focusIndex] ?? null
    readonly property int firstPlatform: values.findIndex(value => value.row === Shell.PlatformRow)

    open: shell.sortingFocus >= 0
    focusIndex: shell.sortingFocus
    acceptLabel: focusedRow?.row === Shell.NeverPlayedRow ? Strings.switches(focusedRow.chosen) : qsTr("Choose")
    header: UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Heading
        text: Strings.sortAndFilter
    }

    function label(value) {
        switch (value.row) {
        case Shell.LastPlayedRow:
            //: An order of games: the last played first.
            return qsTr("Last played");
        case Shell.NameRow:
            //: An order of games: by their names.
            return qsTr("Name");
        case Shell.PlayTimeRow:
            //: An order of games: the longest played first.
            return qsTr("Play time");
        case Shell.NeverPlayedRow:
            //: Shows only the games that the player never played.
            return qsTr("Never played");
        case Shell.PlatformRow:
            //: The games of every platform.
            return value.platform < 0 ? qsTr("All", "platforms") : Strings.platform(value.platform);
        default:
            //: Puts back the order and the filters of the library.
            return qsTr("Reset");
        }
    }

    // The label of the row chosen among those of a kind.
    function chosen(isOfKind) {
        const value = values.find(value => value.chosen && isOfKind(value.row));
        return value ? label(value) : "";
    }

    // The header above the row at `index`; empty for a row under another.
    function sectionHeader(index) {
        if (index === 0)
            //: %1 is the order chosen, such as "Last played".
            return qsTr("Sort by · %1").arg(chosen(row => row === Shell.LastPlayedRow || row === Shell.NameRow || row === Shell.PlayTimeRow));
        if (values[index]?.row === Shell.NeverPlayedRow)
            //: The header of what leaves games out of the library.
            return qsTr("Filter");
        if (index === firstPlatform)
            //: %1 is the platform chosen, such as "Game Boy", or "All".
            return qsTr("Original platform · %1").arg(chosen(row => row === Shell.PlatformRow));
        return "";
    }

    Repeater {
        model: root.values.length

        delegate: MenuRow {
            id: row

            required property int index
            readonly property var value: root.values[index] ?? ({})
            readonly property string sectionHeader: root.sectionHeader(index)
            readonly property bool last: index === root.values.length - 1

            gapAbove: index > 0 && (sectionHeader !== "" || value.row === Shell.ResetRow) ? root.metrics.space4 : 0
            headerHeight: sectionHeader !== "" ? root.metrics.captionLine + root.metrics.space2 : 0
            footerHeight: last ? root.metrics.space4 + root.metrics.captionLine : 0
            y: root.list.places[index]?.top ?? 0
            width: root.list.width
            metrics: root.metrics
            text: root.label(value)
            toggles: value.row === Shell.NeverPlayedRow
            on: value.chosen ?? false
            mark: !toggles && value.chosen ? "check" : ""
            focused: index === root.focusIndex && root.showsFocus

            UiText {
                x: root.metrics.rowPadding
                y: -row.headerHeight
                width: row.width - 2 * x
                metrics: root.metrics
                textStyle: UiText.Caption
                elide: Text.ElideRight
                color: Tokens.textTertiary
                text: row.sectionHeader
            }

            UiText {
                visible: row.last
                x: root.metrics.rowPadding
                y: row.height + root.metrics.space4
                metrics: root.metrics
                textStyle: UiText.Caption
                color: Tokens.textSecondary
                text: Strings.gamesShown(root.shell.libraryOrder.length)
            }
        }
    }
}
