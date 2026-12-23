import QtQuick
import Hearth.Design
import Hearth.Recovery

// Confirms the factory reset, and holds its buttons until the console restarts.
DialogLayer {
    id: root

    required property RecoveryController controller

    shown: controller.confirming
    active: controller.confirming
    buttonLabels: controller.buttonLabels
    confirmsRight: controller.confirmsRight
    hints: {
        if (controller.pending)
            return [];
        const leave = {
            button: HintBar.Back,
            label: qsTr("Cancel")
        };
        // A on Cancel reads the same as B.
        return controller.answer === 0 ? [leave] : [leave,
            {
                button: HintBar.Accept,
                label: qsTr("Erase")
            }
        ];
    }

    Column {
        width: parent.width
        spacing: root.metrics.space3

        UiText {
            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Title
            wrapMode: Text.Wrap
            text: qsTr("Erase everything?")
        }

        UiText {
            width: parent.width
            metrics: root.metrics
            color: Tokens.textSecondary
            wrapMode: Text.Wrap
            text: qsTr("Games, profiles, saves and settings will be erased. This can't be undone.")
        }
    }

    DialogButtons {
        width: parent.width
        metrics: root.metrics
        labels: [qsTr("Cancel"), qsTr("Erase")]
        focusIndex: root.active ? root.controller.answer : -1
        held: root.controller.pending
    }
}
