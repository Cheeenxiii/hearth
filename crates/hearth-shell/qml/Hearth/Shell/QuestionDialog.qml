import QtQuick
import Hearth.Design
import Hearth.Shell

// A dialog that asks before it acts: what the caller puts in it, then Cancel,
// focused when it opens, and the button that acts.
DialogTemplate {
    id: root

    // 0 for Cancel, 1 for the button that acts.
    required property int focusIndex
    // The label of the button that acts.
    required property string confirmation
    default property alias question: body.data

    hints: {
        const back = {
            button: HintBar.Back,
            label: Strings.cancel
        };
        // A on Cancel reads the same as B.
        return focusIndex === 0 ? [back] : [back,
            {
                button: HintBar.Accept,
                label: confirmation
            }
        ];
    }

    Column {
        id: body

        width: parent.width
        spacing: root.spacing
    }

    // From the body's x across the content width, half each; a label too long
    // for its half takes the room it needs from the other button, which keeps
    // its own label whole (design-system.md, Dialog).
    Row {
        id: buttons

        readonly property real room: width - spacing
        readonly property real actWidth: Math.ceil(Math.min(room - cancel.labelWidth, Math.max(room / 2, act.labelWidth)))

        width: parent.width
        spacing: root.metrics.space3

        PillButton {
            id: cancel

            width: buttons.room - buttons.actWidth
            metrics: root.metrics
            focused: root.focusIndex === 0
            text: Strings.cancel
        }

        PillButton {
            id: act

            width: buttons.actWidth
            metrics: root.metrics
            focused: root.focusIndex === 1
            text: root.confirmation
        }
    }
}
