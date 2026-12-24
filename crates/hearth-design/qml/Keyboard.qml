pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design

// The on-screen keyboard: twelve columns by five rows of equal shares, a
// key covering one or more, the gap inside each share.
// Specification: docs/design/keyboard.md.
Item {
    id: root

    required property Metrics metrics
    required property TextEntryView entry
    required property int buttonLabels
    // Whether the keyboard shows its focus: no layer is over it.
    required property bool active

    // What a key without a label reads, empty for one with an icon:
    // word(kind, symbols).
    required property var word
    // Its spoken name: spokenName(kind, label, shift, symbols, revealed).
    required property var spokenName

    // A finger at a point of the keyboard, whose sides are 0 and 1.
    signal touched(int finger, int phase, real x, real y)

    readonly property int columns: 12
    readonly property int rows: 5
    readonly property var faces: entry.faces
    readonly property var keys: faces[entry.face] ?? []
    readonly property int focusedKey: active ? entry.focus : -1
    readonly property bool variantsOpen: entry.variants.length > 0
    readonly property real inset: Math.round(metrics.keyGap / 2)

    // The focused key, or the form chosen, cannot move this way.
    function nudge(direction) {
        push.play(direction);
    }

    function columnX(column: int): real {
        return Math.round(width * column / columns);
    }

    function rowY(row: int): real {
        return Math.round(height * row / rows);
    }

    function icon(kind: int): string {
        switch (kind) {
        case TextEntryView.BackspaceKey:
            return "backspace";
        case TextEntryView.ShiftKey:
            return entry.shift === TextEntryView.ShiftLock ? "arrow-fat-line-up" : entry.shift === TextEntryView.ShiftOnce ? "arrow-fat-up" : "arrow-fat-up-bold";
        case TextEntryView.LeftKey:
            return "caret-left-fill";
        case TextEntryView.RightKey:
            return "caret-right-fill";
        case TextEntryView.SideKey:
            return "arrows-down-up";
        case TextEntryView.RevealKey:
            return entry.revealed ? "eye-slash" : "eye";
        default:
            return "";
        }
    }

    // Dimmed under the forms of a letter, as by the scrim.
    Item {
        anchors.fill: parent
        opacity: root.variantsOpen ? 1 - Tokens.scrim.a : 1

        // Every face is ready, so that changing them delays no key.
        Repeater {
            model: root.faces

            delegate: Item {
                id: face

                required property int index
                required property var modelData
                readonly property var labels: root.entry.labels[index] ?? []
                readonly property bool shown: index === root.entry.face

                anchors.fill: parent
                opacity: shown ? 1 : 0

                Repeater {
                    model: face.modelData

                    delegate: KeyboardKey {
                        required property int index
                        required property var modelData
                        readonly property string label: face.labels[index] ?? ""

                        x: root.columnX(modelData.column) + root.inset
                        y: root.rowY(modelData.row) + root.inset
                        width: root.columnX(modelData.column + modelData.columns) - root.inset - x
                        height: root.rowY(modelData.row + 1) - root.inset - y
                        metrics: root.metrics
                        buttonLabels: root.buttonLabels
                        kind: modelData.kind
                        character: label
                        icon: root.icon(kind)
                        word: label !== "" ? label : root.word(kind, face.index === TextEntryView.SymbolsFace)
                        ready: kind === TextEntryView.DoneKey ? root.entry.ready : modelData.allowed
                        showsGlyph: !root.entry.touch
                        // A locked Shift stays down.
                        lit: face.shown && (index === root.focusedKey || root.entry.pressed.includes(index) || kind === TextEntryView.ShiftKey && root.entry.shift === TextEntryView.ShiftLock)

                        Accessible.role: Accessible.Button
                        Accessible.name: kind === TextEntryView.CharacterKey || kind === TextEntryView.ColonKey ? label : root.spokenName(kind, label, root.entry.shift, face.index === TextEntryView.SymbolsFace, root.entry.revealed)
                        Accessible.ignored: !face.shown
                    }
                }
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
        readonly property var key: root.focusedKey >= 0 ? root.keys[root.focusedKey] : null
        readonly property int column: root.variantsOpen ? root.entry.variantsColumn + root.entry.variantsChosen : key ? key.column : 0
        readonly property int columns: root.variantsOpen || !key ? 1 : key.columns
        readonly property int row: root.variantsOpen ? root.entry.variantsRow : key ? key.row : 0

        visible: key !== null && (root.variantsOpen || !root.entry.pressed.includes(root.focusedKey))
        x: root.columnX(column) + root.inset
        y: root.rowY(row) + root.inset
        width: root.columnX(column + columns) - root.inset - x
        height: root.rowY(row + 1) - root.inset - y
        transform: Nudge {
            id: push

            metrics: root.metrics
        }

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

        function forward(points, phase) {
            points.forEach(point => root.touched(point.pointId, phase, (point.x - slop) / root.width, (point.y - slop) / root.height));
        }

        anchors.fill: parent
        anchors.margins: -slop
        mouseEnabled: false
        onPressed: points => forward(points, TextEntryView.TouchDown)
        onUpdated: points => forward(points, TextEntryView.TouchMoved)
        onReleased: points => forward(points, TextEntryView.TouchUp)
        onCanceled: points => forward(points, TextEntryView.TouchCancelled)
    }
}
