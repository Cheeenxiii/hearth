import QtQuick
import Hearth.Design
import Hearth.Shell

// Removing a profile, over its page; the safe button is focused when it
// opens.
DialogTemplate {
    id: root

    shown: shell.homeDialog === Shell.RemoveProfileDialog
    hints: {
        const cancel = {
            button: HintBar.Back,
            label: qsTr("Cancel")
        };
        // A on Cancel reads the same as B.
        return shell.homeDialogFocus === 0 ? [cancel] : [cancel,
            {
                button: HintBar.Accept,
                //: A button: deletes the profile.
                label: qsTr("Remove")
            }
        ];
    }

    DialogHeader {
        width: parent.width
        metrics: root.metrics
        //: %1 is the name of a profile.
        title: qsTr("Remove %1?").arg(Strings.profileName(root.shell.chosenProfile))

        Avatar {
            width: root.metrics.dialogArt
            metrics: root.metrics
            picture: root.shell.avatarSource(root.shell.chosenProfile.avatar)
        }
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: qsTr("Its saves and play history will be deleted. This can't be undone.")
    }

    Row {
        id: buttons

        readonly property real buttonWidth: (width - spacing) / 2

        width: parent.width
        spacing: root.metrics.space3

        PillButton {
            width: buttons.buttonWidth
            metrics: root.metrics
            focused: root.shell.homeDialogFocus === 0
            text: qsTr("Cancel")
        }

        PillButton {
            width: buttons.buttonWidth
            metrics: root.metrics
            focused: root.shell.homeDialogFocus === 1
            //: A button: deletes the profile.
            text: qsTr("Remove")
        }
    }
}
