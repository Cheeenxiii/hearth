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

    DialogButtons {
        width: parent.width
        metrics: root.metrics
        labels: [Strings.cancel, root.confirmation]
        focusIndex: root.active ? root.focusIndex : -1
        takesTouch: root.takesTouch && root.active
        onTapped: (index, finger) => root.shell.touchTapped(finger, Shell.DialogButtons, index)
    }
}
