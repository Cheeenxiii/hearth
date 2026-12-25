pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design

// A list of ChoiceRows, each as high as the tallest. The list is as high as its
// rows and at most `maxHeight`, past which it scrolls. It makes only the rows that
// show: there may be thousands.
RowList {
    id: root

    required property bool showsFocus
    required property real maxHeight
    // A `{ player, icon, text, avatar, detail, value, checked, held }` for each row;
    // all but the text may be left out.
    required property var rows
    property color checkColor: Tokens.textPrimary
    readonly property real tallest: ruler.implicitHeight
    readonly property int made: Math.max(0, Math.min(rows.length, Math.ceil(maxHeight / tallest) + 1))
    readonly property int firstMade: Math.max(0, Math.min(rows.length - made, Math.floor(scroll / tallest)))

    height: Math.min(contentHeight, maxHeight)
    places: rows.map((row, i) => ({
                top: i * tallest,
                bottom: (i + 1) * tallest,
                stop: i * tallest
            }))

    ChoiceRow {
        id: ruler

        // A row that takes two lines, or the first one.
        readonly property var entry: root.rows.find(row => (row.detail ?? "") !== "" || stacks(row.text, row.value ?? "", row.checked ?? false)) ?? root.rows[0]

        visible: false
        width: root.width
        metrics: root.metrics
        player: root.rows[0]?.player ?? 0
        icon: root.rows[0]?.icon ?? ""
        text: entry?.text ?? ""
        detail: entry?.detail ?? ""
        value: entry?.value ?? ""
        checked: entry?.checked ?? false
    }

    Repeater {
        model: root.made

        delegate: ChoiceRow {
            required property int index
            // Each row keeps its place while that shows.
            readonly property int place: root.firstMade + ((index - root.firstMade) % root.made + root.made) % root.made
            readonly property var modelData: root.rows[place] ?? ({
                    text: ""
                })

            y: place * root.tallest
            width: root.width
            height: root.tallest
            metrics: root.metrics
            player: modelData.player ?? 0
            icon: modelData.icon ?? ""
            text: modelData.text
            avatar: modelData.avatar ?? null
            detail: modelData.detail ?? ""
            value: modelData.value ?? ""
            checked: modelData.checked ?? false
            held: modelData.held ?? false
            checkColor: root.checkColor
            focused: place === root.focusIndex && root.showsFocus
        }
    }
}
