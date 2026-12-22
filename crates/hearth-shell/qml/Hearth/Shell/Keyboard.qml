pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The on-screen keyboard: twelve columns by five rows of equal shares, a
// key covering one or more, the gap inside each share.
// Specification: docs/design/keyboard.md.
Item {
    id: root

    required property Metrics metrics
    required property TextEntryView entry
    required property int buttonLabels

    readonly property int columns: 12
    readonly property int rows: 5
    // The key that starts at each share, null where none does. A key keeps
    // its item when a page has more or fewer keys before it.
    readonly property var shares: {
        const shares = new Array(columns * rows).fill(null);
        entry.keys.forEach((key, index) => {
            shares[key.row * columns + key.column] = {
                index: index,
                kind: key.kind,
                label: key.label,
                columns: key.columns
            };
        });
        return shares;
    }
    readonly property int focusedKey: entry.touch ? -1 : entry.focus
    readonly property bool variantsOpen: entry.variants.length > 0
    readonly property real inset: Math.round(metrics.keyGap / 2)

    function columnX(column: int): real {
        return Math.round(width * column / columns);
    }

    function rowY(row: int): real {
        return Math.round(height * row / rows);
    }

    function icon(kind: int): string {
        switch (kind) {
        case Shell.BackspaceKey:
            return "backspace";
        case Shell.ShiftKey:
            return entry.shift === Shell.ShiftLock ? "arrow-fat-line-up" : entry.shift === Shell.ShiftOnce ? "arrow-fat-up" : "arrow-fat-up-bold";
        case Shell.LeftKey:
            return "caret-left";
        case Shell.RightKey:
            return "caret-right";
        case Shell.RevealKey:
            return entry.revealed ? "eye-slash" : "eye";
        default:
            return "";
        }
    }

    // Dimmed under the forms of a letter, as by the scrim.
    Item {
        anchors.fill: parent
        opacity: root.variantsOpen ? 1 - Tokens.scrim.a : 1

        Repeater {
            model: root.columns * root.rows

            delegate: KeyboardKey {
                id: key

                required property int index
                readonly property var share: root.shares[index]
                readonly property int column: index % root.columns
                readonly property int row: Math.floor(index / root.columns)
                readonly property int position: share ? share.index : -1

                visible: share !== null
                x: root.columnX(column) + root.inset
                y: root.rowY(row) + root.inset
                width: root.columnX(column + (share ? share.columns : 1)) - root.inset - x
                height: root.rowY(row + 1) - root.inset - y
                metrics: root.metrics
                buttonLabels: root.buttonLabels
                kind: share ? share.kind : Shell.CharacterKey
                character: share ? share.label : ""
                icon: root.icon(kind)
                word: Strings.keyWord(kind, root.entry.symbols)
                ready: kind !== Shell.DoneKey || root.entry.ready
                showsGlyph: !root.entry.touch
                // A locked Shift stays down.
                lit: visible && (position === root.focusedKey || root.entry.pressed.includes(position) || kind === Shell.ShiftKey && root.entry.shift === Shell.ShiftLock)

                Accessible.role: Accessible.Button
                Accessible.name: kind === Shell.CharacterKey ? character : Strings.keyName(kind, root.entry.shift, root.entry.symbols, root.entry.revealed)
            }
        }
    }

    Rectangle {
        id: variants

        visible: root.variantsOpen
        x: root.columnX(root.entry.variantsColumn)
        y: root.rowY(root.entry.variantsRow)
        width: root.columnX(root.entry.variantsColumn + root.entry.variants.length) - x
        height: root.rowY(root.entry.variantsRow + 1) - y
        radius: root.metrics.radiusMedium + root.inset
        color: Tokens.bgOverlay

        Repeater {
            model: root.entry.variants

            delegate: KeyboardKey {
                required property int index
                required property string modelData

                x: root.columnX(root.entry.variantsColumn + index) - variants.x + root.inset
                y: root.inset
                width: root.columnX(root.entry.variantsColumn + index + 1) - variants.x - root.inset - x
                height: variants.height - 2 * root.inset
                metrics: root.metrics
                buttonLabels: root.buttonLabels
                character: modelData
                lit: index === root.entry.variantsChosen

                Accessible.role: Accessible.Button
                Accessible.name: character
            }
        }
    }

    // The ring leaves while the focused key is held, which shows the press
    // on a key that focus has already lit.
    Item {
        readonly property var key: root.focusedKey >= 0 ? root.entry.keys[root.focusedKey] : null
        readonly property int column: root.variantsOpen ? root.entry.variantsColumn + root.entry.variantsChosen : key ? key.column : 0
        readonly property int columns: root.variantsOpen || !key ? 1 : key.columns
        readonly property int row: root.variantsOpen ? root.entry.variantsRow : key ? key.row : 0

        visible: key !== null && (root.variantsOpen || !root.entry.pressed.includes(root.focusedKey))
        x: root.columnX(column) + root.inset
        y: root.rowY(row) + root.inset
        width: root.columnX(column + columns) - root.inset - x
        height: root.rowY(row + 1) - root.inset - y

        FocusRing {
            metrics: root.metrics
            targetRadius: root.metrics.radiusMedium
        }
    }

    // Presses arrive as they happen, moves once a frame. The area reaches a
    // little past the keyboard for a finger that lands on its edge.
    MultiPointTouchArea {
        id: touchArea

        readonly property real slop: root.metrics.space4

        function acrossX(point) {
            return Math.min(1, Math.max(0, (point.x - slop) / root.width));
        }

        function acrossY(point) {
            return Math.min(1, Math.max(0, (point.y - slop) / root.height));
        }

        anchors.fill: parent
        anchors.margins: -slop
        mouseEnabled: false
        onPressed: points => points.forEach(point => root.entry.touchPressed(point.pointId, acrossX(point), acrossY(point)))
        onUpdated: points => points.forEach(point => root.entry.touchMoved(point.pointId, acrossX(point), acrossY(point)))
        onReleased: points => points.forEach(point => root.entry.touchReleased(point.pointId, acrossX(point), acrossY(point)))
        onCanceled: points => points.forEach(point => root.entry.touchCancelled(point.pointId))
    }
}
