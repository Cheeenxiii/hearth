pragma ComponentBehavior: Bound

import QtQuick

// What can be done with one thing, in a panel from the left over its screen.
SidePanel {
    id: root

    required property list<int> entries
    // The label and the Phosphor name of an entry.
    required property var label
    required property var icon
    // The entries that open a page, and those that stand apart from the ones
    // above them.
    property list<int> pages
    property list<int> apart
    // The entry that switches something on and off; -1 for none.
    property int toggle: -1
    // Whether it is on.
    property bool on: false

    Repeater {
        model: root.entries

        delegate: MenuRow {
            required property int index
            required property int modelData

            gapAbove: root.apart.includes(modelData) ? root.metrics.space4 : 0
            y: root.list.places[index]?.top ?? 0
            width: root.list.width
            metrics: root.metrics
            text: root.label(modelData)
            icon: root.icon(modelData)
            opensPage: root.pages.includes(modelData)
            toggles: modelData === root.toggle
            on: root.on
            focused: index === root.focusIndex && root.showsFocus
        }
    }
}
