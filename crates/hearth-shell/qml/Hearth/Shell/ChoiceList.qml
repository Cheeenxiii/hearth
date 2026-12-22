pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// A list of ChoiceRows, as high as its rows and at most `maxHeight`, past
// which it scrolls.
RowList {
    id: root

    required property bool showsFocus
    required property real maxHeight
    // A `{ player, icon, text, detail, value, checked }` for each row; all but the
    // text may be left out.
    required property var rows
    property color checkColor: Tokens.textPrimary

    height: Math.min(contentHeight, maxHeight)
    places: rows.map((row, i) => ({
                top: i * metrics.rowHeight,
                stop: i * metrics.rowHeight
            }))

    Repeater {
        model: root.rows

        delegate: ChoiceRow {
            required property int index
            required property var modelData

            y: index * root.metrics.rowHeight
            width: root.width
            metrics: root.metrics
            player: modelData.player ?? 0
            icon: modelData.icon ?? ""
            text: modelData.text
            detail: modelData.detail ?? ""
            value: modelData.value ?? ""
            checked: modelData.checked ?? false
            checkColor: root.checkColor
            focused: index === root.focusIndex && root.showsFocus
        }
    }
}
