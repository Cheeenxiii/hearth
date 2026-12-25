import QtQuick
import Hearth.Design

// The height that suits every row of a long list, which makes only those that
// show: a hidden row as high as the one that takes the most lines.
MenuRow {
    id: root

    required property int count
    // What goes under a label: whether anything does, and what takes several lines.
    readonly property var under: {
        // A call does not make a binding follow the font.
        void caption.font;
        const wrapped = new Set();
        let any = false;
        for (let i = 0; i < count; ++i) {
            const row = root.entry(i);
            if (!stacks(row.text, row.value))
                continue;
            any = true;
            if (caption.advanceWidth(row.value) > room)
                wrapped.add(row.value);
        }
        return {
            any: any,
            wrapped: [...wrapped]
        };
    }

    // The `{ text, value }` of the row at an index: each list gives its own.
    function entry(index: int): var {
        return {
            text: "",
            value: ""
        };
    }

    visible: false
    textHeight: metrics.bodyLine + (under.any ? Math.max(metrics.captionLine, values.implicitHeight) : 0)

    FontMetrics {
        id: caption

        font: one.font
    }

    UiText {
        id: one

        metrics: root.metrics
        textStyle: UiText.Caption
    }

    // One over the other: as high as the highest.
    Item {
        id: values

        implicitHeight: childrenRect.height

        Repeater {
            model: root.under.wrapped

            delegate: UiText {
                required property string modelData

                width: root.room
                metrics: root.metrics
                textStyle: UiText.Caption
                wrapMode: Text.Wrap
                maximumLineCount: root.valueLines
                elide: Text.ElideRight
                text: modelData
            }
        }
    }
}
